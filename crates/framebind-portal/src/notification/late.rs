//! The answer of a post that its show gave up on.

use std::sync::Arc;

use futures_lite::FutureExt;

use super::call::{Answers, Failure};
use super::slots::{LateWait, Link};
use crate::connection::{block_on, drive};

/// The answer that a post still waits for. A slot has one at most, and while it has, the slot sends
/// no other post and its removal, which would come too soon, fails.
///
/// A half waits for it on a thread of its own, and at once: the answers of every slot come over one
/// connection, and after 64 messages that nobody took from this one, no slot gets an answer. Dropped,
/// it is waited for no more, and a post that lands is on screen until a removal behind it.
#[must_use = "a post that lands after its removal stays on screen"]
pub struct LateAnswer<const SLOTS: usize> {
    /// Drops before `wait`, whose drop can end the connection.
    answers: Answers,
    wait: LateWait<SLOTS>,
    slot: usize,
}

impl<const SLOTS: usize> LateAnswer<SLOTS> {
    /// `None` once the half closes.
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

    /// Waits for the answer with no limit, until it comes, the connection ends or the half closes:
    /// whether the post landed, or may have, since the portal or the connection went first, or a
    /// panic was caught. The half then removes the slot's notification, if what it showed there has
    /// ended.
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
        // Before the half is told: its removal fails while the wait goes on.
        drop(wait);
        has_landed
    }
}
