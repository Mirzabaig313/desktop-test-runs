//! `card`: a raised surface whose children are `SPACE.s` apart by default (Q7, 2026-11-18).

use super::app_at;
use crate::tests::{Slot, frame_of, probe};
use crate::{Flex, SPACE, card, text};

/// The gap between a card's two lines, as `shape` leaves the card.
fn gap_between_lines(shape: fn(Flex) -> Flex) -> f32 {
    let (first, second) = (Slot::default(), Slot::default());
    let (a, b) = (first.clone(), second.clone());
    let app = app_at(400, 1.0, move || {
        shape(card((probe(text("One"), &a), probe(text("Two"), &b))))
    });
    let (one, two) = (frame_of(&app, &first), frame_of(&app, &second));
    two.y - (one.y + one.h)
}

#[test]
fn a_card_spaces_its_children_by_space_s() {
    assert_eq!(gap_between_lines(|c| c), SPACE.s);
}

#[test]
fn a_cards_own_gap_wins() {
    assert_eq!(gap_between_lines(|c| c.gap(SPACE.l)), SPACE.l);
    assert_eq!(gap_between_lines(|c| c.gap(0.0)), 0.0);
}
