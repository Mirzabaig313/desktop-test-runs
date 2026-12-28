//! The answer to a post that its show gave up on.

use std::sync::Arc;

use futures_lite::FutureExt;

use super::call::{Answers, Failure};
use super::slots::{LateWait, Link};
use crate::connection::{block_on, drive};

/// The answer that a post still waits for. Until it is settled the slot posts nothing else, and its
/// removal fails.
///
/// Wait for it at once, on a thread of its own: all slots share one connection, and once 64
/// messages are unread here, no slot gets an answer. If it is dropped, a post that lands afterwards
/// stays on screen until it is removed.
#[must_use = "a post that lands after its removal stays on screen"]
pub struct LateAnswer<const SLOTS: usize> {
    /// Declared before `wait`, whose drop can end the connection.
    answers: Answers,
    wait: LateWait<SLOTS>,
    slot: usize,
}

impl<const SLOTS: usize> LateAnswer<SLOTS> {
    /// `None` once the half has closed.
    pub(super) fn begin(
        link: &Arc<Link<SLOTS>>,
        slot: usize,
        answers: Answers,
    ) -> Option<LateAnswer<SLOTS>> {
        let wait = LateWait::begin(link, slot)?;
        Some(LateAnswer {
            answers,
            wait,
            slot,
        })
    }

    /// Waits without a time limit until the answer comes, the connection ends or the half closes.
    /// True if the post landed or may have. The half then removes it if what it showed has ended.
    pub fn wait(self) -> bool {
        let LateAnswer {
            mut answers,
            wait,
            slot,
        } = self;
        let link = wait.user.link();
        let connection = answers.connection();
        let landed = link.caught(|| {
            let answered = async {
                let answered = answers.wait().await;
                !answered.is_err_and(Failure::is_refusal)
            };
            let closed = async {
                link.closed(slot).await;
                false
            };
            block_on(closed.or(answered).or(drive(&connection)))
        });
        drop((answers, connection));
        let has_landed = landed.unwrap_or(true);
        if has_landed {
            link.land_post(slot);
        }
        // Dropped before the half is told: its removal fails while the wait goes on.
        drop(wait);
        has_landed
    }
}
