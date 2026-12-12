import { releases, repository } from './lib/releases';
import init, { Preview } from '../demo/pkg/dashboard';
import packedModule from '../demo/pkg/dashboard_bg.wasm.gz?url';

const base = import.meta.env.BASE_URL;
const desktop = document.querySelector<HTMLElement>('#desktop')!;
const canvas = document.querySelector('canvas')!;
const status = document.querySelector<HTMLElement>('#status')!;
const video = document.querySelector('video')!;
const surface = document.querySelector<HTMLElement>('#surface')!;
let ui: Preview;
let hovering = '';
let timer = 0;

// The Slint window has a minimum logical size. Scale its isolated frame as a unit.
function resize() {
  const scale = Math.min(1, Math.max(1, innerWidth) / 1070, Math.max(1, innerHeight) / 640);
  const width = innerWidth / scale;
  const height = innerHeight / scale;
  Object.assign(desktop.style, {
    width: width + 'px',
    height: height + 'px',
    left: (innerWidth - width * scale) / 2 + 'px',
    top: (innerHeight - height * scale) / 2 + 'px',
    transform: `scale(${scale})`,
  });

  // Supersample SVGs on low-density screens. Winit enforces the window's
  // minimum logical size before CSS transforms, so never go below native DPI.
  const density =
    width <= 1440 && height <= 1000 ? Math.max(devicePixelRatio, 2) : devicePixelRatio;
  const ratio = density / devicePixelRatio;
  canvas.style.setProperty('--resolution', String(ratio));
  if (ui) ui.render_scale(density);
}

// The desktop player uses a native video surface. Place a browser video in the
// bounds exported by the same Slint component, behind its floating controls.
function layoutPlayer() {
  if (video.hidden || hovering) return;
  const [x = 0, y = 0, w, h, ox = 0, oy = 0, ow = 0, oh = 0] = ui.video_rect();
  const left = ox - x,
    top = oy - y;
  const right = left + ow,
    bottom = top + oh;
  Object.assign(video.style, {
    left: x + 'px',
    top: y + 'px',
    width: w + 'px',
    height: h + 'px',
    clipPath: !ow
      ? ''
      : `polygon(evenodd, 0 0,100% 0,100% 100%,0 100%,0 0,
      ${left}px ${top}px,${right}px ${top}px,${right}px ${bottom}px,${left}px ${bottom}px,${left}px ${top}px)`,
  });
}

// Slint owns the buttons and progress bar. Cut their footprints out of
// the video, then clip the whole surface to the scrolling library viewport.
function layoutThumbnail(id: string, rect: Float32Array, favorite: boolean) {
  // Slint may publish geometry just before the hover callback.
  const [x = 0, y = 0, w = 0, h = 0, top = 0, bottom = 0, inset = 0, size = 0, r = 0] = rect;
  queueMicrotask(() => {
    if (hovering !== id || !id) return;
    const button = (left: number, up: number) => {
      const edge = size - 2 * r;
      return `M${left + r} ${up} h${edge} q${r} 0 ${r} ${r} v${edge} q0 ${r} -${r} ${r}
        h-${edge} q-${r} 0 -${r} -${r} v-${edge} q0 -${r} ${r} -${r} Z`;
    };
    const right = w - inset - size;
    const low = h - inset - size;
    const path = `M0 0 H${w} V${h - 2} H0 Z ${button(inset, low)} ${button(right, low)}
      ${favorite ? button(right, inset) : ''}`.replace(/\s+/g, ' ');
    surface.style.clipPath = `inset(${top}px 0 calc(100% - ${bottom}px) 0)`;
    Object.assign(video.style, {
      left: x + 'px',
      top: y + 'px',
      width: w + 'px',
      height: h + 'px',
      clipPath: `path(evenodd, "${path}")`,
    });
    video.hidden = false;
  });
}

function syncPlayer() {
  if (!Number.isFinite(video.duration) || !video.duration || video.readyState < 2) return;
  if (hovering) {
    ui.preview_progress(video.currentTime / video.duration, video.muted);
  } else if (!video.hidden) {
    layoutPlayer();
    ui.playback(video.currentTime, video.duration, !video.paused, video.muted);
  }
}

function stop() {
  clearInterval(timer);
  video.pause();
  video.hidden = true;
  hovering = '';
  surface.style.clipPath = '';
}

function play(id: string, preview = false) {
  // A favorite toggle rebuilds the same tile under the pointer.
  if (preview && id && hovering === id) return;
  stop();
  if (!id) return;
  hovering = preview ? id : '';
  video.loop = preview;
  video.hidden = preview;
  video.muted = true;
  video.src = base + 'media/' + id + '.mp4';
  if (!preview) requestAnimationFrame(layoutPlayer);
  void video.play().catch(syncPlayer);
  // Only the Slint controls need polling. The browser presents all video frames.
  timer = window.setInterval(syncPlayer, 100);
}

const links = { github: repository, releases, notices: base + 'notices.txt' };
Object.assign(window, {
  previewMedia: {
    play,
    stop,
    layout: layoutThumbnail,
    hover: (id: string) => play(id, true),
    toggle: () => (video.paused ? void video.play().catch(syncPlayer) : video.pause()),
    mute: () => {
      video.muted = !video.muted;
    },
    seek: (ratio: number) => {
      if (Number.isFinite(video.duration)) video.currentTime = video.duration * ratio;
    },
    download(id: string, image: boolean) {
      const link = document.createElement('a');
      link.download = id + (image ? '.webp' : '.mp4');
      link.href = base + 'media/' + link.download;
      link.click();
    },
    window_action(action: 'close' | 'resize' | keyof typeof links) {
      if (action === 'close' || action === 'resize') parent.postMessage(action, location.origin);
      else window.open(links[action], '_blank', 'noopener,noreferrer');
    },
  },
});

async function start() {
  resize();
  window.addEventListener('resize', resize);
  if ('DecompressionStream' in window) {
    const response = await fetch(packedModule);
    if (!response.ok || !response.body) throw new Error('Failed to load dashboard');
    const bytes =
      response.headers.get('Content-Encoding') === 'gzip'
        ? response.body
        : response.body.pipeThrough(new DecompressionStream('gzip'));
    await init({
      module_or_path: new Response(bytes, {
        headers: { 'Content-Type': 'application/wasm' },
      }),
    });
  } else {
    await init();
  }
  ui = new Preview();
  resize();
  window.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !ui.back()) parent.postMessage('close', location.origin);
  });
  status.hidden = true;
}

start().catch((error) => {
  console.error(error);
  status.querySelector('span')!.textContent =
    'The demo couldn’t start. Try a browser with WebGL enabled.';
  status.querySelector('button')!.hidden = false;
});
status
  .querySelector('button')!
  .addEventListener('click', () => parent.postMessage('close', location.origin));
