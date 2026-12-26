//! A PulseAudio connection and its event loop stay on their owning thread.
use anyhow::{Context, Result, ensure};
use libpulse_binding::{
    context,
    mainloop::standard::Mainloop,
    operation::{Operation, State},
    time::MicroSeconds,
};
use std::time::{Duration, Instant};

pub(super) struct Client {
    pub context: context::Context,
    mainloop: Mainloop,
    deadline: Instant,
}

impl Client {
    pub fn connect() -> Result<Self> {
        let mainloop = Mainloop::new().context("Create PulseAudio event loop")?;
        let mut context =
            context::Context::new(&mainloop, "clipp-rs").context("Create audio client")?;
        context.connect(None, context::FlagSet::NOAUTOSPAWN, None)?;
        let mut client = Self {
            context,
            mainloop,
            deadline: Instant::now() + Duration::from_secs(2),
        };
        while client.context.get_state() != context::State::Ready {
            client.discover()?;
        }
        Ok(client)
    }

    pub fn wait<T: ?Sized>(&mut self, mut operation: Operation<T>) -> Result<()> {
        while operation.get_state() == State::Running {
            if let Err(error) = self.discover() {
                if operation.get_state() == State::Running {
                    operation.cancel();
                }
                return Err(error);
            }
        }
        ensure!(
            operation.get_state() == State::Done,
            "Audio query cancelled"
        );
        Ok(())
    }

    fn discover(&mut self) -> Result<()> {
        ensure!(Instant::now() < self.deadline, "Audio server timed out");
        self.poll()
    }

    pub fn poll(&mut self) -> Result<()> {
        // Bound the wait even if a server stops sending data during shutdown.
        self.mainloop.prepare(Some(MicroSeconds(50_000)))?;
        self.mainloop.poll()?;
        self.mainloop.dispatch()?;
        ensure!(
            self.context.get_state().is_good(),
            "PulseAudio server disconnected"
        );
        Ok(())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.context.disconnect();
    }
}
