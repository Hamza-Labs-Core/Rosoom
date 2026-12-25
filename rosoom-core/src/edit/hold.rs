// SPDX-License-Identifier: MPL-2.0
//! A key that is held down moves the selection many times, as one step to undo.
use super::*;
use std::time::Duration;

/// A longer time without a move starts a new step. It is longer than any
/// system waits before a key that is held down repeats for the first time.
const PAUSE: Duration = Duration::from_secs(2);

/// An arrow key, and what it moves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    /// Where the key points: `(-1, 0)` is the left one.
    pub way: (i8, i8),
    pub page: usize,
    /// All that is selected, in any order.
    pub cells: Vec<Cell>,
}

/// What a session remembers of the key.
#[derive(Clone, Debug, Default)]
pub(super) struct Hold {
    last: Option<Last>,
    /// The key is being worked on: its edits belong to one step.
    busy: bool,
    /// The last thing to undo is the step of this key.
    recorded: bool,
}

#[derive(Clone, Debug)]
struct Last {
    held: Held,
    at: Duration,
    /// The document after the last move.
    revision: u64,
}

impl Movement {
    /// This step and a later one as one: what both changed was as it is here.
    fn join(&mut self, later: Self) {
        let nodes: HashSet<usize> = self.nodes.iter().map(|n| n.0).collect();
        let edges: HashSet<usize> = self.edges.iter().map(|e| e.0).collect();
        let new = later.nodes.into_iter().filter(|n| !nodes.contains(&n.0));
        self.nodes.extend(new);
        let new = later.edges.into_iter().filter(|e| !edges.contains(&e.0));
        self.edges.extend(new);
    }
}

impl DiagramSession {
    /// An arrow key goes down, or repeats because it is held down. What is
    /// edited until [`Self::pressed`] is one step to undo. It is part of the
    /// step before it if the same key is still held, on the same selection,
    /// with nothing else done since and without a pause. `at` is the time on
    /// any clock that goes forward.
    pub fn press(&mut self, mut held: Held, repeats: bool, at: Duration) {
        held.cells.sort_unstable();
        let goes_on = repeats
            && self.hold.last.as_ref().is_some_and(|last| {
                last.held == held
                    && last.revision == self.revision
                    && at.checked_sub(last.at).is_some_and(|gone| gone <= PAUSE)
            });
        self.hold.recorded &= goes_on;
        self.hold.busy = true;
        self.hold.last = Some(Last {
            held,
            at,
            revision: self.revision,
        });
    }

    /// The edits of the key are done.
    pub fn pressed(&mut self) {
        self.hold.busy = false;
        if let Some(last) = &mut self.hold.last {
            last.revision = self.revision;
        }
    }

    /// Whatever key is held, the next move is a new step.
    pub fn let_go(&mut self) {
        self.hold = Hold::default();
    }

    /// Something was recorded as a step of its own, or could not be.
    pub(super) fn step_recorded(&mut self, kept: bool) {
        self.hold.recorded = kept && self.hold.busy;
    }

    /// Does this change belong to the step before it?
    pub(super) fn joins_step(&self, change: Option<&Change>) -> bool {
        self.hold.busy
            && self.hold.recorded
            && self
                .undo_stack
                .back()
                .is_some_and(|step| match (&step.change, change) {
                    (Change::Pages(_), None | Some(Change::Move(..) | Change::Node(..)))
                    | (Change::Move(..), None) => true,
                    (Change::Move(page, _), Some(Change::Move(other, _))) => page == other,
                    _ => false,
                })
    }

    /// Make this change part of the step before it. As in `record`, a move was
    /// made already, and any other edit comes after this.
    pub(super) fn join_step(&mut self, change: Option<Change>) {
        let Some(step) = self.undo_stack.back_mut() else {
            return;
        };
        let was = step.approx_bytes;
        match (change, &mut step.change) {
            (Some(Change::Move(_, later)), Change::Move(_, first)) => {
                first.join(later);
                step.approx_bytes = first.size();
            }
            (None, change) => {
                if let Change::Move(page, first) = change {
                    // From here on, whole pages: as they were before the first move.
                    let mut pages = self.pages.clone();
                    first.swap(&mut pages[*page]);
                    step.approx_bytes = approx_pages_bytes(&pages);
                    *change = Change::Pages(pages);
                }
            }
            // The whole pages from before the first move are there.
            _ => {}
        }
        let now = step.approx_bytes;
        if now > MAX_HISTORY_BYTES {
            self.undo_stack.clear();
            self.history_bytes = 0;
            self.step_recorded(false);
            return;
        }
        self.history_bytes = self.history_bytes.saturating_sub(was).saturating_add(now);
        self.trim_history();
    }
}
