use super::{BLOCK, Packet, Stereo, mix_packets};
use nnnoiseless::DenoiseState;
use std::collections::VecDeque;

/// RNNoise reconstructs the previous 10 ms block. Use one block of the
/// mixer's existing 80 ms delivery buffer so the microphone stays on time.
pub(super) struct MicFilter {
    channels: [Box<DenoiseState<'static>>; 2],
    primed: bool,
}

impl MicFilter {
    pub(super) fn new() -> Self {
        Self {
            channels: std::array::from_fn(|_| DenoiseState::new()),
            primed: false,
        }
    }

    fn process(&mut self, frames: &mut [Stereo; BLOCK], mono: bool) {
        const SCALE: f32 = 32768.;
        let mut output = [0.; DenoiseState::FRAME_SIZE];
        for (ch, filter) in self
            .channels
            .iter_mut()
            .enumerate()
            .take(if mono { 1 } else { 2 })
        {
            let input = frames.map(|frame| frame[ch] * SCALE);
            filter.process_frame(&mut output, &input);
            for (frame, sample) in frames.iter_mut().zip(output) {
                frame[ch] = sample / SCALE;
                if mono {
                    frame[1] = frame[0];
                }
            }
        }
    }

    pub(super) fn render(
        &mut self,
        queue: &mut VecDeque<Packet>,
        start: u64,
        mic: &mut [Stereo; BLOCK],
        gain: f32,
        mono: bool,
    ) {
        if !self.primed {
            mix_packets(queue, start, mic, 1., mono);
            self.process(mic, mono);
            mic.fill([0.; 2]);
            self.primed = true;
        }
        mix_packets(queue, start + BLOCK as u64, mic, 1., mono);
        self.process(mic, mono);
        for frame in mic {
            for sample in frame {
                *sample *= gain;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compensates_one_frame_of_delay_and_keeps_stereo_channels_independent() {
        let mut filter = MicFilter::new();
        let mut samples = vec![[0.; 2]; 2 * BLOCK];
        samples[BLOCK / 2][0] = 0.8;
        let mut queue = VecDeque::from([Packet { start: 0, samples }]);
        let mut mic = [[0.; 2]; BLOCK];
        filter.render(&mut queue, 0, &mut mic, 1., false);
        let peak = mic
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a[0].abs().total_cmp(&b[0].abs()))
            .unwrap();
        assert_eq!(peak.0, BLOCK / 2);
        assert!(mic.iter().all(|frame| frame[1] == 0.));
        assert!(queue.is_empty());
    }

    #[test]
    fn attenuates_stationary_noise_and_preserves_centered_mono() {
        let mut filter = MicFilter::new();
        let mut seed = 1u32;
        let (mut dry, mut filtered, mut fan) = (0., 0., 0.);
        // Give the adaptive model a second to learn the noise floor, then
        // measure a full second instead of an individual 10 ms frame.
        for i in 0..200 {
            let mut mic = std::array::from_fn(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                // Low-pass noise like an idling fan.
                fan = 0.95 * fan + 0.005 * seed as i32 as f32 / i32::MAX as f32;
                [fan; 2]
            });
            let power = |frames: &[Stereo; BLOCK]| frames.iter().map(|s| s[0] * s[0]).sum::<f32>();
            if i >= 100 {
                dry += power(&mic);
            }
            filter.process(&mut mic, true);
            assert!(mic.iter().all(|[l, r]| l == r && l.is_finite()));
            if i >= 100 {
                filtered += power(&mic);
            }
        }
        assert!(filtered < dry * 0.5, "filtered {filtered}, dry {dry}");
    }
}
