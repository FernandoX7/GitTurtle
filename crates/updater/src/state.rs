//! Monotonic generation-guarded updater state machine.

use crate::origin::InstallOrigin;

/// Summary of a verified available update surfaced to the UI layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub build: u64,
    pub published_at: String,
    pub summary: String,
    pub release_notes_url: String,
    pub archive_size: Option<u64>,
    pub stale_feed_note: Option<String>,
}

/// All lifecycle states for the cross-platform updater UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdaterState {
    Idle,
    Checking,
    UpToDate {
        checked_at_unix: Option<i64>,
        stale_feed_note: Option<String>,
    },
    Available(AvailableUpdate),
    Downloading {
        update: AvailableUpdate,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Verifying {
        update: AvailableUpdate,
    },
    ReadyToInstall {
        update: AvailableUpdate,
    },
    WaitingForGitWrites {
        update: AvailableUpdate,
    },
    Installing {
        update: AvailableUpdate,
    },
    ManagedByPackageManager {
        origin: InstallOrigin,
        update: AvailableUpdate,
    },
    Error {
        message: String,
    },
}

impl UpdaterState {
    /// Returns `true` while an active network, verification, write-drain, or install step runs.
    #[must_use]
    pub const fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking
                | Self::Downloading { .. }
                | Self::Verifying { .. }
                | Self::WaitingForGitWrites { .. }
                | Self::Installing { .. }
        )
    }
}

/// Generation-counter guard ensuring stale background updater replies are discarded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateMachine {
    generation: u64,
    state: UpdaterState,
}

impl Default for StateMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl StateMachine {
    /// Creates a new state machine in [`UpdaterState::Idle`] at generation `0`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            generation: 0,
            state: UpdaterState::Idle,
        }
    }

    /// Returns the current monotonic generation token.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the current [`UpdaterState`].
    #[must_use]
    pub const fn state(&self) -> &UpdaterState {
        &self.state
    }

    /// Advances the generation token, enters [`UpdaterState::Checking`], and returns
    /// the token to attach to the spawned worker job.
    pub fn begin_check(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.state = UpdaterState::Checking;
        self.generation
    }

    /// Transitions to `next` only if `generation` matches the current generation.
    /// Returns `true` when applied and `false` when the stale reply was discarded.
    pub fn apply(&mut self, generation: u64, next: UpdaterState) -> bool {
        if generation != self.generation {
            return false;
        }
        self.state = next;
        true
    }

    /// Cancels in-flight work by advancing the generation token and returning to `Idle`.
    pub fn cancel(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.state = UpdaterState::Idle;
        self.generation
    }

    /// Resets the state machine to [`UpdaterState::Idle`] and invalidates prior generations.
    pub fn reset_idle(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.state = UpdaterState::Idle;
    }
}
