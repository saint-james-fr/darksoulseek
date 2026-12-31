use super::World;

impl World {
    /// Runs two due jobs beside each other, as the queue does for two releases.
    pub fn run_two_at_once(&mut self) {
        let (one, two) = self
            .runtime
            .block_on(async { tokio::join!(self.runner.run_one(), self.runner.run_one()) });
        assert!(
            one.expect("job runner").is_some() && two.expect("job runner").is_some(),
            "two jobs were due"
        );
        drop(self.drain_notices());
    }
}
