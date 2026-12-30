//! Loads that do not pile up. The watcher asks for a load on each change,
//! and an agent can change files faster than git reads them.

/// Lets a load run once at a time. A request while it runs makes it run
/// once more at the end, since its result can be from before the request.
/// Any number of requests makes one more run.
#[derive(Debug, Default)]
pub(super) struct Once {
    running: bool,
    again: bool,
}

impl Once {
    /// Ask for a load. Returns whether to start it now.
    pub(super) fn request(&mut self) -> bool {
        self.again = self.running;
        !std::mem::replace(&mut self.running, true)
    }

    /// The load is done. Returns whether to ask for it again.
    pub(super) fn finish(&mut self) -> bool {
        self.running = false;
        std::mem::take(&mut self.again)
    }

    pub(super) fn running(&self) -> bool {
        self.running
    }
}

#[cfg(test)]
mod tests {
    use super::Once;

    #[test]
    fn requests_during_a_load_make_one_more() {
        let mut load = Once::default();
        assert!(load.request());
        assert!(!load.request());
        assert!(!load.request());
        assert!(load.finish());
        // The one more run.
        assert!(load.request());
        assert!(load.running());
        assert!(!load.finish());
        assert!(!load.running());
        assert!(load.request());
    }
}
