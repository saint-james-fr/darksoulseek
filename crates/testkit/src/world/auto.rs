use std::collections::BTreeSet;
use std::sync::Arc;

use domain::ReleaseId;
use dss_core::Notice;
use dss_core::auto_hunt::{AutoFacts, AutoPass, LiveAuto};
use dss_core::clock::Clock as _;

use super::World;
use crate::library::shared_library_fs;

impl World {
    /// The facts the app itself reads before a pass, against this scenario's library.
    pub fn live_auto(&self) -> LiveAuto {
        let library = Arc::clone(&self.library);
        let mut facts = self
            .block_on(LiveAuto::read(&self.app, library))
            .expect("auto facts");
        facts.space = shared_library_fs(Arc::clone(&self.library)).1;
        facts
    }

    /// One auto pass with the given facts (disk and volumes), then the queue drains. Each hunt or download it
    /// starts is a commit, so the pass is checked the way a user command is.
    pub fn auto_pass(&mut self, facts: &dyn AutoFacts) -> AutoPass {
        let before = self.history_by_release();
        let app = self.app.clone();
        let pass = self
            .runtime
            .block_on(app.auto_pass(facts))
            .expect("auto pass");
        self.timeline.record(
            self.clock.now(),
            "auto",
            format!("pass started {} ({:?})", pass.started, pass.paused),
        );
        let after = self.history_by_release();
        let committed: BTreeSet<ReleaseId> = after
            .iter()
            .filter(|(release, rows)| before.get(*release) != Some(*rows))
            .map(|(release, _)| *release)
            .collect();
        let announced: BTreeSet<ReleaseId> = self
            .drain_notices()
            .into_iter()
            .filter_map(|notice| match notice {
                Notice::ReleaseChanged { release, .. } => Some(release),
                Notice::JobsChanged(_)
                | Notice::EngineChanged
                | Notice::RankingChanged
                | Notice::SettingsChanged
                | Notice::NeedsYouChanged => None,
            })
            .collect();
        assert_eq!(
            announced,
            committed,
            "each release the pass changed announces itself once\n{}",
            self.timeline.render()
        );
        self.run_until_idle();
        pass
    }
}
