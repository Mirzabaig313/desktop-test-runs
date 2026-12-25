use std::collections::HashMap;

use crate::*;

/// Text stand-in: 10 dp per character, 20 dp per line, breaks anywhere.
#[derive(Default)]
struct FakeText {
    chars: HashMap<NodeId, usize>,
    calls: usize,
}

impl Measure for FakeText {
    fn measure(
        &mut self,
        node: NodeId,
        max_width: Option<f32>,
        _max_height: Option<f32>,
    ) -> (f32, f32) {
        self.calls += 1;
        let n = self.chars.get(&node).copied().unwrap_or(0) as f32;
        let natural = n * 10.0;
        match max_width {
            Some(mw) if natural > mw => {
                let per_line = (mw / 10.0).floor().max(1.0);
                ((per_line * 10.0).min(natural), (n / per_line).ceil() * 20.0)
            }
            _ => (natural, if n > 0.0 { 20.0 } else { 0.0 }),
        }
    }
}

fn dp(v: f32) -> Dimension {
    Dimension::Dp(v)
}

fn boxed(w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        width: dp(w),
        height: dp(h),
        ..Default::default()
    }
}

fn row(w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        direction: Direction::Row,
        width: dp(w),
        height: dp(h),
        ..Default::default()
    }
}

fn run(t: &mut LayoutTree, root: NodeId, avail: (f32, f32)) {
    t.compute(root, avail, &mut FakeText::default());
}

fn fr(x: f32, y: f32, w: f32, h: f32) -> LayoutFrame {
    LayoutFrame { x, y, w, h }
}

fn tree_with(root: LayoutStyle, kids: &[LayoutStyle]) -> (LayoutTree, NodeId, Vec<NodeId>) {
    let mut t = LayoutTree::new();
    let r = t.new_node(root, false);
    let ids: Vec<NodeId> = kids.iter().map(|s| t.new_node(*s, false)).collect();
    t.set_children(r, &ids);
    (t, r, ids)
}

#[test]
fn row_with_fixed_children_and_gap() {
    let root = LayoutStyle {
        gap: 10.0,
        ..row(300.0, 100.0)
    };
    let (mut t, r, k) = tree_with(root, &[boxed(50.0, 20.0), boxed(60.0, 30.0)]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(r), fr(0.0, 0.0, 300.0, 100.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 50.0, 20.0));
    assert_eq!(t.frame(k[1]), fr(60.0, 0.0, 60.0, 30.0));
}

#[test]
fn column_stretch_cross_axis() {
    let child = LayoutStyle {
        height: dp(40.0),
        ..Default::default()
    };
    let (mut t, r, k) = tree_with(LayoutStyle::default(), &[child, child]);
    run(&mut t, r, (200.0, 300.0));
    assert_eq!(t.frame(r), fr(0.0, 0.0, 200.0, 300.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 200.0, 40.0));
    assert_eq!(t.frame(k[1]), fr(0.0, 40.0, 200.0, 40.0));
}

#[test]
fn grow_distributes_free_space_by_weight() {
    let a = LayoutStyle {
        grow: 1.0,
        basis: dp(0.0),
        ..Default::default()
    };
    let b = LayoutStyle {
        grow: 2.0,
        basis: dp(0.0),
        ..Default::default()
    };
    let (mut t, r, k) = tree_with(row(300.0, 50.0), &[a, b]);
    run(&mut t, r, (300.0, 50.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 100.0, 50.0));
    assert_eq!(t.frame(k[1]), fr(100.0, 0.0, 200.0, 50.0));

    // With a fixed sibling the remainder is shared.
    let fixed = boxed(60.0, 10.0);
    let (mut t, r, k) = tree_with(row(300.0, 50.0), &[fixed, a, b]);
    run(&mut t, r, (300.0, 50.0));
    assert_eq!(t.frame(k[1]).w, 80.0);
    assert_eq!(t.frame(k[2]).w, 160.0);
}

#[test]
fn shrink_respects_min_width() {
    let a = boxed(80.0, 10.0);
    let b = LayoutStyle {
        min_width: dp(70.0),
        ..boxed(80.0, 10.0)
    };
    let (mut t, r, k) = tree_with(row(100.0, 10.0), &[a, b]);
    run(&mut t, r, (100.0, 10.0));
    assert_eq!(t.frame(k[0]).w, 30.0);
    assert_eq!(t.frame(k[1]).w, 70.0);
    assert_eq!(t.frame(k[1]).x, 30.0);
}

#[test]
fn justify_variants() {
    let xs = |j: Justify| {
        let root = LayoutStyle {
            justify: j,
            ..row(100.0, 10.0)
        };
        let (mut t, r, k) = tree_with(root, &[boxed(20.0, 10.0), boxed(20.0, 10.0)]);
        run(&mut t, r, (100.0, 10.0));
        (t.frame(k[0]).x, t.frame(k[1]).x)
    };
    assert_eq!(xs(Justify::Start), (0.0, 20.0));
    assert_eq!(xs(Justify::Center), (30.0, 50.0));
    assert_eq!(xs(Justify::End), (60.0, 80.0));
    assert_eq!(xs(Justify::SpaceBetween), (0.0, 80.0));
    assert_eq!(xs(Justify::SpaceAround), (15.0, 65.0));
    assert_eq!(xs(Justify::SpaceEvenly), (20.0, 60.0));
}

#[test]
fn align_self_overrides() {
    let root = LayoutStyle {
        align_items: Align::Start,
        ..row(100.0, 100.0)
    };
    let plain = LayoutStyle {
        width: dp(10.0),
        ..Default::default()
    };
    let stretch = LayoutStyle {
        align_self: Some(Align::Stretch),
        ..plain
    };
    let end = LayoutStyle {
        align_self: Some(Align::End),
        height: dp(20.0),
        ..plain
    };
    let center = LayoutStyle {
        align_self: Some(Align::Center),
        height: dp(20.0),
        ..plain
    };
    let (mut t, r, k) = tree_with(root, &[plain, stretch, end, center]);
    run(&mut t, r, (100.0, 100.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 10.0, 0.0));
    assert_eq!(t.frame(k[1]), fr(10.0, 0.0, 10.0, 100.0));
    assert_eq!(t.frame(k[2]), fr(20.0, 80.0, 10.0, 20.0));
    assert_eq!(t.frame(k[3]), fr(30.0, 40.0, 10.0, 20.0));
}

#[test]
fn padding_and_margin() {
    let root = LayoutStyle {
        padding: Edges::all(10.0),
        ..boxed(200.0, 200.0)
    };
    let child = LayoutStyle {
        margin: Edges::all(5.0),
        height: dp(30.0),
        ..Default::default()
    };
    let (mut t, r, k) = tree_with(root, &[child, child]);
    run(&mut t, r, (200.0, 200.0));
    assert_eq!(t.frame(k[0]), fr(15.0, 15.0, 170.0, 30.0));
    assert_eq!(t.frame(k[1]), fr(15.0, 55.0, 170.0, 30.0));
}

#[test]
fn percent_of_definite_parent() {
    let child = LayoutStyle {
        width: Dimension::Percent(50.0),
        height: Dimension::Percent(25.0),
        ..Default::default()
    };
    let root = LayoutStyle {
        padding: Edges::all(10.0),
        ..boxed(220.0, 120.0)
    };
    let (mut t, r, k) = tree_with(root, &[child]);
    run(&mut t, r, (500.0, 500.0));
    // Percent of the content box: (220 - 20) / 2 and (120 - 20) / 4.
    assert_eq!(t.frame(k[0]), fr(10.0, 10.0, 100.0, 25.0));
}

#[test]
fn percent_of_auto_parent_is_auto() {
    // The middle box is as wide as its text; a percentage child cannot size it.
    let mut t = LayoutTree::new();
    let r = t.new_node(row(300.0, 300.0), false);
    let mid = t.new_node(
        LayoutStyle {
            direction: Direction::Row,
            ..Default::default()
        },
        false,
    );
    let leaf = t.new_node(
        LayoutStyle {
            width: Dimension::Percent(50.0),
            ..Default::default()
        },
        true,
    );
    t.set_children(mid, &[leaf]);
    t.set_children(r, &[mid]);
    let mut text = FakeText::default();
    text.chars.insert(leaf, 4);
    t.compute(r, (300.0, 300.0), &mut text);
    // Intrinsic pass: the percentage is Auto, so the leaf is its natural 40 wide.
    assert_eq!(t.frame(mid).w, 40.0);
    // Then the box is definite and the percentage resolves against it.
    assert_eq!(t.frame(leaf).w, 20.0);
    assert!(t.frame(mid).h.is_finite());
}

#[test]
fn absolute_child_is_placed_by_inset_outside_flow() {
    let root = LayoutStyle {
        padding: Edges::all(8.0),
        ..boxed(200.0, 200.0)
    };
    let abs = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(20.0),
            start: Some(10.0),
            ..Offsets::default()
        },
        ..boxed(30.0, 30.0)
    };
    let abs_stretch = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(5.0),
            start: Some(10.0),
            end: Some(10.0),
            bottom: None,
        },
        height: dp(5.0),
        ..Default::default()
    };
    let abs_right = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            end: Some(4.0),
            bottom: Some(6.0),
            ..Offsets::default()
        },
        ..boxed(30.0, 10.0)
    };
    let flow = boxed(50.0, 50.0);
    let (mut t, r, k) = tree_with(root, &[flow, abs, abs_stretch, abs_right, flow]);
    run(&mut t, r, (200.0, 200.0));
    // Flow children ignore the absolute ones.
    assert_eq!(t.frame(k[0]), fr(8.0, 8.0, 50.0, 50.0));
    assert_eq!(t.frame(k[4]), fr(8.0, 58.0, 50.0, 50.0));
    // Offsets are measured from the padding box, which starts at the parent's border box.
    assert_eq!(t.frame(k[1]), fr(10.0, 20.0, 30.0, 30.0));
    assert_eq!(t.frame(k[2]), fr(10.0, 5.0, 180.0, 5.0));
    assert_eq!(t.frame(k[3]), fr(166.0, 184.0, 30.0, 10.0));
    assert_eq!(t.frame(r), fr(0.0, 0.0, 200.0, 200.0));
}

#[test]
fn measured_leaf_wraps_to_available_width() {
    let mut t = LayoutTree::new();
    let r = t.new_node(LayoutStyle::default(), false);
    let stretched = t.new_node(LayoutStyle::default(), true);
    let start = t.new_node(
        LayoutStyle {
            align_self: Some(Align::Start),
            ..Default::default()
        },
        true,
    );
    let short = t.new_node(
        LayoutStyle {
            align_self: Some(Align::Start),
            ..Default::default()
        },
        true,
    );
    t.set_children(r, &[stretched, start, short]);
    let mut text = FakeText::default();
    text.chars
        .extend([(stretched, 25), (start, 25), (short, 3)]);
    t.compute(r, (100.0, 500.0), &mut text);
    // 25 chars = 250 dp natural; 10 chars per line at 100 dp -> 3 lines.
    assert_eq!(t.frame(stretched), fr(0.0, 0.0, 100.0, 60.0));
    assert_eq!(t.frame(start), fr(0.0, 60.0, 100.0, 60.0));
    assert_eq!(t.frame(short), fr(0.0, 120.0, 30.0, 20.0));
}

#[test]
fn degenerate_inputs_give_finite_frames() {
    let nan = f32::NAN;
    let inf = f32::INFINITY;
    let wild = LayoutStyle {
        direction: Direction::Row,
        gap: nan,
        padding: Edges::all(-4.0),
        margin: Edges {
            top: inf,
            end: nan,
            bottom: -9.0,
            start: 3.0,
        },
        width: Dimension::Percent(nan),
        height: dp(-10.0),
        min_width: dp(500.0),
        max_width: dp(100.0), // min > max
        min_height: Dimension::Percent(inf),
        grow: nan,
        shrink: -3.0,
        basis: dp(inf),
        inset: Offsets {
            top: Some(nan),
            end: Some(inf),
            bottom: Some(-1.0),
            start: Some(nan),
        },
        ..Default::default()
    };
    let big = boxed(1.0e30, 1.0e30);
    let pct = LayoutStyle {
        width: Dimension::Percent(150.0),
        height: Dimension::Percent(-20.0),
        ..Default::default()
    };
    let abs = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(inf),
            end: Some(inf),
            bottom: Some(inf),
            start: Some(inf),
        },
        ..wild
    };
    let sizes = [
        (0.0, 0.0),
        (-5.0, -5.0),
        (f32::NAN, f32::NAN),
        (inf, 3.0),
        (1.0, 1.0),
        (f32::MAX, f32::MAX),
    ];
    for avail in sizes {
        for root_style in [LayoutStyle::default(), row(0.0, 0.0), wild] {
            let (mut t, r, k) = tree_with(root_style, &[wild, big, big, pct, abs, wild]);
            let leaf = t.new_node(wild, true);
            t.set_children(k[0], &[leaf]);
            let mut text = FakeText::default();
            text.chars.insert(leaf, 7);
            t.compute(r, avail, &mut text);
            for id in std::iter::once(r).chain(k.iter().copied()).chain([leaf]) {
                let f = t.frame(id);
                assert!(
                    f.x.is_finite() && f.y.is_finite() && f.w.is_finite() && f.h.is_finite(),
                    "non-finite {f:?} for avail {avail:?}"
                );
                assert!(
                    f.w >= 0.0 && f.h >= 0.0,
                    "negative size {f:?} for avail {avail:?}"
                );
            }
        }
    }
}

#[test]
fn min_greater_than_max_uses_min() {
    let s = LayoutStyle {
        min_width: dp(80.0),
        max_width: dp(20.0),
        ..boxed(50.0, 10.0)
    };
    let (mut t, r, k) = tree_with(row(300.0, 10.0), &[s]);
    run(&mut t, r, (300.0, 10.0));
    assert_eq!(t.frame(k[0]).w, 80.0);
}

#[test]
fn clean_subtree_skips_measure() {
    let mut t = LayoutTree::new();
    let r = t.new_node(row(200.0, 100.0), false);
    let a = t.new_node(
        LayoutStyle {
            grow: 1.0,
            ..Default::default()
        },
        true,
    );
    let b = t.new_node(
        LayoutStyle {
            grow: 1.0,
            ..Default::default()
        },
        true,
    );
    t.set_children(r, &[a, b]);
    let mut text = FakeText::default();
    text.chars.extend([(a, 30), (b, 10)]);
    t.compute(r, (200.0, 100.0), &mut text);
    let first_calls = text.calls;
    assert!(first_calls > 0);
    let before = (t.frame(a), t.frame(b));

    t.compute(r, (200.0, 100.0), &mut text);
    assert_eq!(text.calls, first_calls, "clean tree must not re-measure");
    assert_eq!(before, (t.frame(a), t.frame(b)));

    // Dirtying one leaf re-measures only that leaf's queries, not the clean sibling.
    text.chars.insert(a, 5);
    t.mark_dirty(a);
    let calls_before = text.calls;
    t.compute(r, (200.0, 100.0), &mut text);
    assert!(text.calls > calls_before);
    assert!(t.frame(a).w >= 0.0);
    let after_dirty = text.calls;
    t.compute(r, (200.0, 100.0), &mut text);
    assert_eq!(text.calls, after_dirty);

    // A different available size lays out again.
    t.compute(r, (300.0, 100.0), &mut text);
    assert_eq!(t.frame(r).w, 200.0); // fixed width root
    let s = LayoutStyle {
        width: dp(120.0),
        ..row(0.0, 100.0)
    };
    t.set_style(
        r,
        LayoutStyle {
            width: s.width,
            ..row(0.0, 100.0)
        },
    );
    t.compute(r, (300.0, 100.0), &mut text);
    assert_eq!(t.frame(r).w, 120.0);
}

#[test]
fn remove_frees_subtree() {
    let mut t = LayoutTree::new();
    let r = t.new_node(LayoutStyle::default(), false);
    let a = t.new_node(boxed(10.0, 10.0), false);
    let b = t.new_node(boxed(10.0, 10.0), false);
    let c = t.new_node(boxed(10.0, 10.0), false);
    t.set_children(a, &[b]);
    t.set_children(r, &[a, c]);
    run(&mut t, r, (100.0, 100.0));
    assert_eq!(t.node_count(), 4);
    assert_eq!(t.frame(c).y, 10.0);

    t.remove(a);
    assert_eq!(t.node_count(), 2);
    assert!(!t.contains(a) && !t.contains(b));
    assert_eq!(t.frame(b), LayoutFrame::default());

    run(&mut t, r, (100.0, 100.0));
    assert_eq!(
        t.frame(c).y,
        0.0,
        "parent re-laid out without the removed child"
    );

    // Slots are reused without resurrecting stale ids; stale ids are harmless.
    let d = t.new_node(LayoutStyle::default(), false);
    assert_ne!(d, a);
    t.set_children(r, &[a, b, d, r]);
    t.set_style(a, LayoutStyle::default());
    t.mark_dirty(b);
    t.remove(a);
    assert_eq!(t.node_count(), 3);
}

#[test]
fn set_children_refuses_cycles_and_moves_children() {
    let mut t = LayoutTree::new();
    let a = t.new_node(LayoutStyle::default(), false);
    let b = t.new_node(LayoutStyle::default(), false);
    t.set_children(a, &[b]);
    t.set_children(b, &[a]); // would make a cycle
    run(&mut t, a, (10.0, 10.0));
    let c = t.new_node(LayoutStyle::default(), false);
    t.set_children(c, &[b]); // moves b out of a
    run(&mut t, c, (10.0, 10.0));
    assert_eq!(t.frame(b).w, 10.0);
}

#[test]
fn offsets_zero_both_sides_stretch() {
    let abs = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(0.0),
            end: Some(0.0),
            top: Some(0.0),
            bottom: Some(0.0),
        },
        ..Default::default()
    };
    let (mut t, r, k) = tree_with(boxed(120.0, 80.0), &[abs]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 120.0, 80.0));
}

#[test]
fn right_only_anchors_right() {
    let abs = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            end: Some(0.0),
            bottom: Some(5.0),
            ..Offsets::default()
        },
        ..boxed(30.0, 10.0)
    };
    let unset = LayoutStyle {
        position: Position::Absolute,
        ..boxed(30.0, 10.0)
    };
    let (mut t, r, k) = tree_with(boxed(100.0, 100.0), &[abs, unset]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(70.0, 85.0, 30.0, 10.0));
    assert_eq!(t.frame(k[1]), fr(0.0, 0.0, 30.0, 10.0));
}

#[test]
fn shrink_floor_at_zero_counts_as_violation() {
    // X shrinks hard (factor 1000), Y is capped at 50. X's proposal goes below zero, which is a
    // min violation; with the total violation positive X freezes at 0 and Y takes the rest.
    let x = LayoutStyle {
        shrink: 1000.0,
        ..boxed(10.0, 10.0)
    };
    let y = LayoutStyle {
        max_width: dp(50.0),
        ..boxed(60.0, 10.0)
    };
    let (mut t, r, k) = tree_with(row(20.0, 10.0), &[x, y]);
    run(&mut t, r, (20.0, 10.0));
    assert_eq!(t.frame(k[0]).w, 0.0);
    assert_eq!(t.frame(k[1]).w, 20.0);
}

#[test]
fn percent_is_capped_at_100() {
    let c = LayoutStyle {
        width: Dimension::Percent(150.0),
        height: Dimension::Percent(100.0),
        ..Default::default()
    };
    let (mut t, r, k) = tree_with(boxed(200.0, 50.0), &[c]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 200.0, 50.0));
}

#[test]
fn fixed_size_floors_at_padding() {
    let c = LayoutStyle {
        padding: Edges::all(10.0),
        ..boxed(5.0, 5.0)
    };
    let (mut t, r, k) = tree_with(row(100.0, 100.0), &[c]);
    run(&mut t, r, (100.0, 100.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 20.0, 20.0));
}

#[test]
fn shrink_is_weighted_by_basis_times_shrink() {
    let (mut t, r, k) = tree_with(row(90.0, 10.0), &[boxed(100.0, 10.0), boxed(50.0, 10.0)]);
    run(&mut t, r, (90.0, 10.0));
    // Overflow 60 split 100:50 -> 40 and 20.
    assert_eq!(t.frame(k[0]).w, 60.0);
    assert_eq!(t.frame(k[1]).w, 30.0);
    assert_eq!(t.frame(k[1]).x, 60.0);
}

#[test]
fn grow_capped_by_max_width_hands_rest_to_sibling() {
    let a = LayoutStyle {
        grow: 1.0,
        basis: dp(0.0),
        max_width: dp(50.0),
        ..Default::default()
    };
    let b = LayoutStyle {
        grow: 1.0,
        basis: dp(0.0),
        ..Default::default()
    };
    let (mut t, r, k) = tree_with(row(300.0, 10.0), &[a, b]);
    run(&mut t, r, (300.0, 10.0));
    assert_eq!(t.frame(k[0]).w, 50.0);
    assert_eq!(t.frame(k[1]).w, 250.0);
    assert_eq!(t.frame(k[1]).x, 50.0);
}

#[test]
fn justify_with_negative_free_space_falls_back_to_start() {
    let none = LayoutStyle {
        shrink: 0.0,
        ..boxed(40.0, 10.0)
    };
    for j in [
        Justify::Start,
        Justify::Center,
        Justify::End,
        Justify::SpaceBetween,
        Justify::SpaceAround,
        Justify::SpaceEvenly,
    ] {
        let root = LayoutStyle {
            justify: j,
            ..row(50.0, 10.0)
        };
        let (mut t, r, k) = tree_with(root, &[none, none]);
        run(&mut t, r, (50.0, 10.0));
        assert_eq!(t.frame(k[0]).x, 0.0, "{j:?}");
        assert_eq!(t.frame(k[1]).x, 40.0, "{j:?}");
    }
}

#[test]
fn degenerate_inputs_give_concrete_frames() {
    // min > max: min wins.
    let s = LayoutStyle {
        min_width: dp(500.0),
        max_width: dp(100.0),
        ..boxed(10.0, 10.0)
    };
    let (mut t, r, k) = tree_with(row(1000.0, 10.0), &[s]);
    run(&mut t, r, (1000.0, 10.0));
    assert_eq!(t.frame(k[0]).w, 500.0);

    // Percent of a 0-size parent.
    let p = LayoutStyle {
        width: Dimension::Percent(50.0),
        height: Dimension::Percent(50.0),
        ..Default::default()
    };
    let (mut t, r, k) = tree_with(LayoutStyle::default(), &[p]);
    run(&mut t, r, (0.0, 0.0));
    assert_eq!(t.frame(r), fr(0.0, 0.0, 0.0, 0.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 0.0, 0.0));

    // 1e30 is capped at MAX_DP (cross axis) and shrinks into the line (main axis).
    let (mut t, r, k) = tree_with(row(100.0, 100.0), &[boxed(1.0e30, 1.0e30)]);
    run(&mut t, r, (100.0, 100.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 100.0, crate::MAX_DP));

    // Negative and NaN available sizes give a 0 x 0 root.
    let (mut t, r, _) = tree_with(LayoutStyle::default(), &[boxed(10.0, 10.0)]);
    run(&mut t, r, (-5.0, f32::NAN));
    assert_eq!(t.frame(r), fr(0.0, 0.0, 0.0, 0.0));
}

#[test]
fn stale_cache_child_style_change_updates_parent() {
    let mut t = LayoutTree::new();
    let r = t.new_node(LayoutStyle::default(), false);
    let p = t.new_node(LayoutStyle::default(), false);
    let c = t.new_node(boxed(10.0, 30.0), false);
    t.set_children(p, &[c]);
    t.set_children(r, &[p]);
    run(&mut t, r, (100.0, 100.0));
    assert_eq!(t.frame(p), fr(0.0, 0.0, 100.0, 30.0));
    t.set_style(c, boxed(10.0, 50.0));
    run(&mut t, r, (100.0, 100.0));
    assert_eq!(t.frame(p), fr(0.0, 0.0, 100.0, 50.0));
    assert_eq!(t.frame(c), fr(0.0, 0.0, 10.0, 50.0));
}

#[test]
fn stale_cache_reparent_remove_and_parent_resize() {
    let mut t = LayoutTree::new();
    let r = t.new_node(LayoutStyle::default(), false);
    let a = t.new_node(LayoutStyle::default(), false);
    let b = t.new_node(LayoutStyle::default(), false);
    let c = t.new_node(
        LayoutStyle {
            align_self: Some(Align::End),
            ..boxed(50.0, 30.0)
        },
        false,
    );
    t.set_children(a, &[c]);
    t.set_children(r, &[a, b]);
    run(&mut t, r, (100.0, 200.0));
    assert_eq!(t.frame(a), fr(0.0, 0.0, 100.0, 30.0));
    assert_eq!(t.frame(b), fr(0.0, 30.0, 100.0, 0.0));
    assert_eq!(t.frame(c), fr(50.0, 0.0, 50.0, 30.0));

    // Parent size changes, child size does not: the child moves.
    run(&mut t, r, (200.0, 200.0));
    assert_eq!(t.frame(c), fr(150.0, 0.0, 50.0, 30.0));

    // Reparent.
    t.set_children(b, &[c]);
    run(&mut t, r, (200.0, 200.0));
    assert_eq!(t.frame(a), fr(0.0, 0.0, 200.0, 0.0));
    assert_eq!(t.frame(b), fr(0.0, 0.0, 200.0, 30.0));
    assert_eq!(t.frame(c), fr(150.0, 0.0, 50.0, 30.0));

    // Remove.
    t.remove(c);
    run(&mut t, r, (200.0, 200.0));
    assert_eq!(t.frame(b), fr(0.0, 0.0, 200.0, 0.0));
}

#[test]
fn set_children_large_is_linear() {
    const K: usize = 10_000;
    let mut t = LayoutTree::new();
    let a = t.new_node(LayoutStyle::default(), false);
    let b = t.new_node(LayoutStyle::default(), false);
    let kids: Vec<NodeId> = (0..K)
        .map(|_| t.new_node(LayoutStyle::default(), false))
        .collect();
    let mut input = 0;
    t.set_children(a, &kids);
    input += K;
    let reversed: Vec<NodeId> = kids.iter().rev().copied().collect();
    t.set_children(a, &reversed);
    input += K;
    // Half moves to `b`, given twice, with `b` itself: duplicates and `b` are ignored.
    let mut half: Vec<NodeId> = kids[..K / 2].to_vec();
    half.extend_from_slice(&kids[..K / 2]);
    half.push(b);
    t.set_children(b, &half);
    input += half.len();
    t.set_children(a, &[b]);
    input += 1;
    assert!(
        t.set_children_ops <= 8 * input,
        "{} ops for {input} children",
        t.set_children_ops
    );
    assert_eq!(t.node(b).map(|n| n.children.len()), Some(K / 2));
    assert_eq!(t.node(b).and_then(|n| n.parent), Some(a));
    // The other half was dropped from `a`, detached.
    assert_eq!(t.node(kids[K - 1]).and_then(|n| n.parent), None);
    assert_eq!(t.node(kids[0]).and_then(|n| n.parent), Some(b));
    // Still no cycles: `a` is `b`'s parent, so `b` cannot take `a`, nor a child its ancestor.
    t.set_children(b, &[a, kids[0]]);
    assert_eq!(
        t.node(b).map(|n| n.children.as_slice()),
        Some(&[kids[0]][..])
    );
    t.set_children(kids[0], &[a, b, kids[1]]);
    assert_eq!(
        t.node(kids[0]).map(|n| n.children.as_slice()),
        Some(&[kids[1]][..])
    );
    assert_eq!(t.node(kids[1]).and_then(|n| n.parent), Some(kids[0]));
    assert_eq!(
        t.node(b).map(|n| n.children.as_slice()),
        Some(&[kids[0]][..])
    );
}

#[test]
fn set_children_survives_stamp_wraparound() {
    let mut t = LayoutTree::new();
    let a = t.new_node(LayoutStyle::default(), false);
    let b = t.new_node(LayoutStyle::default(), false);
    t.set_children(a, &[b]);
    for i in 0..5 {
        t.stamp = u32::MAX - 4 + i;
        // `a` is `b`'s ancestor: refused at every point of the wrap.
        t.set_children(b, &[a, a]);
        assert_eq!(t.node(b).map(|n| n.children.len()), Some(0));
        assert_eq!(t.node(a).map(|n| n.children.as_slice()), Some(&[b][..]));
    }
}

/// A chain of `n` nodes with 1 dp padding all round, each the only child of the one before.
fn padded_chain(t: &mut LayoutTree, n: usize) -> Vec<NodeId> {
    let pad = LayoutStyle {
        padding: Edges {
            top: 1.0,
            end: 1.0,
            bottom: 1.0,
            start: 1.0,
        },
        ..Default::default()
    };
    let ids: Vec<NodeId> = (0..n).map(|_| t.new_node(pad, false)).collect();
    // Bottom up, so each `set_children` dirties a one-node ancestor chain.
    for i in (0..n - 1).rev() {
        t.set_children(ids[i], &[ids[i + 1]]);
    }
    ids
}

/// Runs `f` on a thread with the default 2 MiB test stack, set explicitly so a larger
/// `RUST_MIN_STACK` cannot hide an overflow.
fn on_2_mib_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(f)
        .expect("spawn the layout thread")
        .join()
        .expect("the layout thread panicked");
}

#[test]
fn deep_tree_is_cut_at_max_depth_without_overflowing_the_stack() {
    on_2_mib_stack(|| {
        const N: usize = 10_000;
        let cap = crate::flex::MAX_DEPTH;
        let mut t = LayoutTree::new();
        let ids = padded_chain(&mut t, N);
        // A text leaf at the very bottom, far past the cap: never measured.
        let leaf = t.new_node(LayoutStyle::default(), true);
        t.set_children(ids[N - 1], &[leaf]);
        let mut text = FakeText::default();
        text.chars.insert(leaf, 5);
        t.compute(ids[0], (1000.0, 1000.0), &mut text);

        assert_eq!(t.frame(ids[0]), fr(0.0, 0.0, 1000.0, 1000.0));
        for (d, &id) in ids.iter().enumerate().take(cap + 1).skip(1) {
            // Stretched across, 1 dp in from each side, and as tall as the padding of the
            // nodes down to depth `cap`, whose children are left out.
            let w = 1000.0 - 2.0 * d as f32;
            let h = 2.0 * (cap - d + 1) as f32;
            assert_eq!(t.frame(id), fr(1.0, 1.0, w, h), "depth {d}");
        }
        for (d, &id) in ids.iter().enumerate().skip(cap + 1) {
            assert_eq!(t.frame(id), LayoutFrame::default(), "depth {d}");
        }
        assert_eq!(t.frame(leaf), LayoutFrame::default());
        assert_eq!(text.calls, 0, "a leaf past the cap is never measured");
        assert_eq!(t.depth_cuts, 1);

        // A second pass over the same tree warns no more.
        t.mark_dirty(leaf);
        t.compute(ids[0], (1000.0, 1000.0), &mut text);
        assert_eq!(t.depth_cuts, 1, "one warning per tree, not per pass");
        assert_eq!(
            t.frame(ids[cap]),
            fr(1.0, 1.0, 1000.0 - 2.0 * cap as f32, 2.0)
        );
        assert_eq!(t.frame(ids[cap + 1]), LayoutFrame::default());
    });
}

#[test]
fn depth_cut_is_not_kept_once_the_subtree_is_shallow_enough() {
    let cap = crate::flex::MAX_DEPTH;
    let mut t = LayoutTree::new();
    let ids = padded_chain(&mut t, cap + 10);
    run(&mut t, ids[0], (1000.0, 1000.0));
    // At depth `cap - 1`: its own padding and its child's; the grandchild is left out.
    let x = ids[cap - 1];
    assert_eq!(t.frame(x).h, 4.0);

    // Lifted to depth 1, its chain of 11 nodes fits. Nothing in that chain changed, so a
    // size cached while it was cut would wrongly survive the move.
    t.set_children(ids[0], &[x]);
    run(&mut t, ids[0], (1000.0, 1000.0));
    assert_eq!(t.frame(x), fr(1.0, 1.0, 998.0, 22.0));
    assert_eq!(t.frame(ids[cap + 9]), fr(1.0, 1.0, 978.0, 2.0));
    assert_eq!(t.depth_cuts, 1);
}

/// A row whose growing items freeze one pass at a time (CSS Flexbox 9.7 step 4): each item's
/// weight is half the one before, and its max sits 1 dp per unit of weight under its share, so
/// every pass clamps one more item and hands the rest of the space on. Built in `f64`.
fn staircase(id: NodeId, n: usize) -> (Vec<crate::flex::Item>, f32) {
    let g: Vec<f64> = (0..n).map(|k| 0.5f64.powi(k as i32)).collect();
    let mut tail = vec![0.0; n + 1];
    for k in (0..n).rev() {
        tail[k] = tail[k + 1] + g[k];
    }
    // `share` is the space per unit of weight in the pass that freezes item `k`.
    let mut share = 10.0f64;
    let avail = share * tail[0];
    let mut items = Vec::with_capacity(n);
    for k in 0..n {
        let max = (share - 1.0) * g[k];
        items.push(crate::flex::Item::flexible(
            id,
            0.0,
            0.0,
            max as f32,
            g[k] as f32,
            1.0,
        ));
        if k + 1 < n {
            share += g[k] / (tail[k] - g[k]);
        }
    }
    (items, avail as f32)
}

#[test]
fn wide_row_resolves_in_bounded_passes() {
    const N: usize = 10_000;
    let mut t = LayoutTree::new();
    let id = t.new_node(LayoutStyle::default(), false);
    let (mut items, avail) = staircase(id, 16);
    // The rest of the row: inflexible, zero-width items.
    items.extend((16..N).map(|_| crate::flex::Item::flexible(id, 0.0, 0.0, MAX_DP, 0.0, 0.0)));
    let passes = crate::flex::resolve_lengths(&mut items, avail, crate::flex::MAX_FLEX_PASSES);
    assert!(passes >= 8, "the staircase takes many passes: {passes}");
    assert!(passes <= crate::flex::MAX_FLEX_PASSES);
    let mut sum = 0.0;
    for it in &items {
        let (min, max) = it.limits();
        assert!(it.target().is_finite() && (min..=max).contains(&it.target()));
        sum += it.target();
    }
    // The staircase's later steps are a few ulps wide, so `f32` loses a sliver of the space.
    assert!((sum - avail).abs() < avail * 1e-4, "{sum} of {avail} used");
}

#[test]
fn flex_passes_stop_at_the_cap() {
    let mut t = LayoutTree::new();
    let id = t.new_node(LayoutStyle::default(), false);
    let (mut items, avail) = staircase(id, 16);
    let passes = crate::flex::resolve_lengths(&mut items, avail, 3);
    assert_eq!(passes, 3);
    // Items still unfrozen keep their last proposal, clamped to their limits.
    let mut sum = 0.0;
    for it in &items {
        let (min, max) = it.limits();
        assert!(it.target().is_finite() && (min..=max).contains(&it.target()));
        sum += it.target();
    }
    // The line misses `avail` by the last pass's total violation: the third pass clamped item 2
    // (weight 1/4) 1 dp per unit of weight under its share, so 0.25 dp is left unused, and
    // nothing overflows.
    let short = avail - sum;
    assert!((0.0..=0.25 + 1e-4).contains(&short), "{short} dp short");
}

/// A small seeded generator (64-bit LCG), so the search below is the same on every run.
struct Lcg(u64);

impl Lcg {
    /// A float in `[0, 1)`.
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[test]
fn seeded_staircases_stay_under_the_pass_cap() {
    let mut t = LayoutTree::new();
    let id = t.new_node(LayoutStyle::default(), false);
    let mut rng = Lcg(0x5eed_f1e7);
    let mut most = 0;
    for _ in 0..400 {
        // A staircase like `staircase`, with a random length, weight ratio, step and scale.
        let n = 4 + (rng.next() * 37.0) as usize;
        let ratio = 0.3 + rng.next() * 0.4;
        let step = 0.2 + rng.next() * 1.3;
        let scale = 2f64.powi((rng.next() * 12.0) as i32);
        let g: Vec<f64> = (0..n).map(|k| scale * ratio.powi(k as i32)).collect();
        let mut tail = vec![0.0; n + 1];
        for k in (0..n).rev() {
            tail[k] = tail[k + 1] + g[k];
        }
        let mut share = 5.0 + rng.next() * 45.0;
        let avail = share * tail[0];
        let mut items = Vec::with_capacity(n);
        for k in 0..n {
            let max = ((share - step) * g[k]).max(0.0);
            items.push(crate::flex::Item::flexible(
                id,
                0.0,
                0.0,
                max as f32,
                g[k] as f32,
                1.0,
            ));
            if k + 1 < n {
                share += step * g[k] / (tail[k] - g[k]);
            }
        }
        let passes =
            crate::flex::resolve_lengths(&mut items, avail as f32, crate::flex::MAX_FLEX_PASSES);
        assert!(passes <= crate::flex::MAX_FLEX_PASSES);
        most = most.max(passes);
    }
    println!("most passes over 400 seeded staircases: {most}");
    // `f32` resolution keeps even these well under the cap (see `MAX_FLEX_PASSES`).
    assert!(most < crate::flex::MAX_FLEX_PASSES, "{most} passes");
}

#[test]
fn clean_chain_moved_deeper_is_cut() {
    let cap = crate::flex::MAX_DEPTH;
    let mut t = LayoutTree::new();
    // A clean 200-level chain whose root keeps one fixed size, so after the move every node
    // in it is clean and asked for the size it already has.
    let inner = padded_chain(&mut t, 200);
    t.set_style(
        inner[0],
        LayoutStyle {
            padding: Edges {
                top: 1.0,
                end: 1.0,
                bottom: 1.0,
                start: 1.0,
            },
            ..boxed(500.0, 500.0)
        },
    );
    run(&mut t, inner[0], (500.0, 500.0));
    assert_eq!(t.frame(inner[199]).h, 2.0);
    assert_eq!(t.depth_cuts, 0);

    // Wrapped in 100 parents: the chain now runs from depth 100 to depth 299.
    let outer = padded_chain(&mut t, 100);
    t.set_children(outer[99], &[inner[0]]);
    run(&mut t, outer[0], (2000.0, 2000.0));
    for (i, &id) in inner.iter().enumerate() {
        let depth = 100 + i;
        if depth > cap {
            assert_eq!(t.frame(id), LayoutFrame::default(), "depth {depth}");
        } else {
            assert!(t.frame(id).w > 0.0 && t.frame(id).h > 0.0, "depth {depth}");
        }
    }
    // The node at the cap is laid out again with its children left out.
    assert_eq!(t.frame(inner[cap - 100]).h, 2.0);
    assert_eq!(t.depth_cuts, 1);
}

#[test]
fn chain_ending_at_max_depth_is_not_cut() {
    let cap = crate::flex::MAX_DEPTH;
    let mut t = LayoutTree::new();
    // Depths 0 to `cap`: the deepest node is still laid out.
    let ids = padded_chain(&mut t, cap + 1);
    run(&mut t, ids[0], (1000.0, 1000.0));
    for (d, &id) in ids.iter().enumerate().skip(1) {
        let w = 1000.0 - 2.0 * d as f32;
        let h = 2.0 * (cap - d + 1) as f32;
        assert_eq!(t.frame(id), fr(1.0, 1.0, w, h), "depth {d}");
    }
    assert_eq!(t.depth_cuts, 0);
}

#[test]
fn a_cut_keeps_the_caches_it_did_not_touch() {
    let mut t = LayoutTree::new();
    let root = t.new_node(LayoutStyle::default(), false);
    let deep = padded_chain(&mut t, crate::flex::MAX_DEPTH + 20);
    let text = t.new_node(LayoutStyle::default(), true);
    t.set_children(root, &[deep[0], text]);
    let mut m = FakeText::default();
    m.chars.insert(text, 12);
    t.compute(root, (1000.0, 1000.0), &mut m);
    let measured = m.calls;
    assert!(measured > 0);
    assert_eq!(t.depth_cuts, 1);

    // A clean pass reuses everything, the cut included.
    t.compute(root, (1000.0, 1000.0), &mut m);
    assert_eq!(m.calls, measured, "a clean pass measures nothing");
    // A change deep in the cut branch leaves the text sibling's caches alone.
    t.mark_dirty(deep[100]);
    t.compute(root, (1000.0, 1000.0), &mut m);
    assert_eq!(
        m.calls, measured,
        "the sibling's sizes survive a cut elsewhere"
    );
    // Stretched across the column, under the deep branch.
    assert_eq!(t.frame(text), fr(0.0, t.frame(deep[0]).h, 1000.0, 20.0));
    assert_eq!(
        t.frame(deep[crate::flex::MAX_DEPTH + 1]),
        LayoutFrame::default()
    );
    assert_eq!(t.depth_cuts, 1);
}

#[test]
fn depth_warning_returns_once_the_tree_is_shallow_again() {
    let mut t = LayoutTree::new();
    let ids = padded_chain(&mut t, crate::flex::MAX_DEPTH + 10);
    run(&mut t, ids[0], (1000.0, 1000.0));
    assert_eq!(t.depth_cuts, 1);
    // A clean pass over the same too-deep tree stays quiet.
    run(&mut t, ids[0], (1000.0, 1000.0));
    assert_eq!(t.depth_cuts, 1);
    // Shallow again: no cut, so the next time it goes too deep it warns again.
    t.set_children(ids[100], &[]);
    run(&mut t, ids[0], (1000.0, 1000.0));
    assert_eq!(t.depth_cuts, 1);
    t.set_children(ids[100], &[ids[101]]);
    run(&mut t, ids[0], (1000.0, 1000.0));
    assert_eq!(t.depth_cuts, 2);
}

#[test]
fn depth_cuts_are_taken_once_per_spell() {
    let mut t = LayoutTree::new();
    let ids = padded_chain(&mut t, crate::flex::MAX_DEPTH + 10);
    assert_eq!(t.take_depth_cuts(), 0);
    run(&mut t, ids[0], (1000.0, 1000.0));
    run(&mut t, ids[0], (1000.0, 1000.0));
    assert_eq!(t.take_depth_cuts(), 1, "one spell, two passes");
    assert_eq!(t.take_depth_cuts(), 0, "taken");
    // Shallow, then too deep again: a second spell.
    t.set_children(ids[100], &[]);
    run(&mut t, ids[0], (1000.0, 1000.0));
    t.set_children(ids[100], &[ids[101]]);
    run(&mut t, ids[0], (1000.0, 1000.0));
    assert_eq!(t.take_depth_cuts(), 1);
}

// Row wrap (P2 task 2b).

/// A row `w` dp wide that wraps, as tall as its lines.
fn wrap_row(w: f32) -> LayoutStyle {
    LayoutStyle {
        direction: Direction::Row,
        wrap: FlexWrap::Wrap,
        width: dp(w),
        ..Default::default()
    }
}

/// A 500 dp tall column holding one node styled `outer`, whose children are `kids`; returns the
/// tree, the root, the node and its children.
fn in_column(
    outer: LayoutStyle,
    kids: &[LayoutStyle],
) -> (LayoutTree, NodeId, NodeId, Vec<NodeId>) {
    let mut t = LayoutTree::new();
    let root = t.new_node(LayoutStyle::default(), false);
    let node = t.new_node(outer, false);
    let ids: Vec<NodeId> = kids.iter().map(|s| t.new_node(*s, false)).collect();
    t.set_children(node, &ids);
    t.set_children(root, &[node]);
    (t, root, node, ids)
}

/// One case of `a_row_without_wrap_is_unchanged`: a container and its children, whether they
/// fit on one line (so setting wrap changes nothing), and the frames expected, when written out.
struct Unwrapped {
    name: &'static str,
    root: LayoutStyle,
    kids: Vec<LayoutStyle>,
    fits: bool,
    /// `Some(align)`: the container sits, sized to its content, in a 500 dp column that
    /// aligns it so; `None`: the container is the root.
    parent: Option<Align>,
    expect: Option<Vec<LayoutFrame>>,
}

#[test]
fn a_row_without_wrap_is_unchanged() {
    assert_eq!(LayoutStyle::default().wrap, FlexWrap::NoWrap);
    let grow = |g: f32| LayoutStyle {
        grow: g,
        basis: dp(0.0),
        ..boxed(0.0, 10.0)
    };
    let justified = |j: Justify| LayoutStyle {
        justify: j,
        ..row(100.0, 10.0)
    };
    let pct = |p: f32| LayoutStyle {
        width: Dimension::Percent(p),
        height: dp(10.0),
        ..Default::default()
    };
    let abs = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            end: Some(0.0),
            top: Some(0.0),
            ..Offsets::default()
        },
        ..boxed(30.0, 10.0)
    };
    let cases = [
        Unwrapped {
            name: "gap",
            root: LayoutStyle {
                gap: 10.0,
                ..row(200.0, 50.0)
            },
            kids: vec![boxed(40.0, 10.0); 3],
            fits: true,
            parent: None,
            expect: Some(vec![
                fr(0.0, 0.0, 40.0, 10.0),
                fr(50.0, 0.0, 40.0, 10.0),
                fr(100.0, 0.0, 40.0, 10.0),
            ]),
        },
        Unwrapped {
            name: "grow",
            root: row(300.0, 50.0),
            kids: vec![boxed(60.0, 10.0), grow(1.0), grow(2.0)],
            fits: true,
            parent: None,
            expect: Some(vec![
                fr(0.0, 0.0, 60.0, 10.0),
                fr(60.0, 0.0, 80.0, 10.0),
                fr(140.0, 0.0, 160.0, 10.0),
            ]),
        },
        Unwrapped {
            name: "shrink",
            root: row(90.0, 10.0),
            kids: vec![boxed(100.0, 10.0), boxed(50.0, 10.0)],
            fits: false,
            parent: None,
            expect: Some(vec![fr(0.0, 0.0, 60.0, 10.0), fr(60.0, 0.0, 30.0, 10.0)]),
        },
        Unwrapped {
            name: "justify center",
            root: justified(Justify::Center),
            kids: vec![boxed(20.0, 10.0); 2],
            fits: true,
            parent: None,
            expect: Some(vec![fr(30.0, 0.0, 20.0, 10.0), fr(50.0, 0.0, 20.0, 10.0)]),
        },
        Unwrapped {
            name: "justify space-between",
            root: justified(Justify::SpaceBetween),
            kids: vec![boxed(20.0, 10.0); 3],
            fits: true,
            parent: None,
            expect: None,
        },
        Unwrapped {
            name: "justify space-evenly",
            root: justified(Justify::SpaceEvenly),
            kids: vec![boxed(20.0, 10.0); 3],
            fits: true,
            parent: None,
            expect: None,
        },
        // Centred in the 40 dp content height: 10 dp padding, 5 dp margin, 5 dp of free space.
        Unwrapped {
            name: "padding, margins and alignment",
            root: LayoutStyle {
                padding: Edges::all(10.0),
                align_items: Align::Center,
                ..row(200.0, 60.0)
            },
            kids: vec![
                LayoutStyle {
                    margin: Edges::all(5.0),
                    ..boxed(30.0, 20.0)
                },
                LayoutStyle::default(),
            ],
            fits: true,
            parent: None,
            expect: Some(vec![fr(15.0, 20.0, 30.0, 20.0), fr(50.0, 30.0, 0.0, 0.0)]),
        },
        Unwrapped {
            name: "percentages",
            root: row(200.0, 40.0),
            kids: vec![pct(50.0), pct(25.0), pct(25.0)],
            fits: true,
            parent: None,
            expect: None,
        },
        Unwrapped {
            name: "absolute child",
            root: row(200.0, 50.0),
            kids: vec![boxed(30.0, 10.0), abs, boxed(30.0, 10.0)],
            fits: true,
            parent: None,
            expect: None,
        },
        Unwrapped {
            name: "column",
            root: LayoutStyle {
                gap: 5.0,
                ..boxed(100.0, 50.0)
            },
            kids: vec![boxed(30.0, 30.0), boxed(30.0, 30.0)],
            fits: false,
            parent: None,
            expect: None,
        },
        // Sized to content, percentages count as `Auto` (as in CSS): an empty row.
        Unwrapped {
            name: "fit-content percentages",
            root: LayoutStyle {
                direction: Direction::Row,
                ..Default::default()
            },
            kids: vec![pct(25.0), pct(25.0)],
            fits: true,
            parent: Some(Align::Center),
            expect: None,
        },
    ];
    for case in &cases {
        let frames = |wrap: Option<FlexWrap>| {
            let root = match wrap {
                Some(wrap) => LayoutStyle { wrap, ..case.root },
                None => case.root,
            };
            let (mut t, r, k) = tree_with(root, &case.kids);
            let top = match case.parent {
                Some(align) => {
                    let top = t.new_node(
                        LayoutStyle {
                            align_items: align,
                            ..Default::default()
                        },
                        false,
                    );
                    t.set_children(top, &[r]);
                    top
                }
                None => r,
            };
            run(&mut t, top, (500.0, 500.0));
            std::iter::once(r)
                .chain(k)
                .map(|id| t.frame(id))
                .collect::<Vec<_>>()
        };
        let default = frames(None);
        assert_eq!(frames(Some(FlexWrap::NoWrap)), default, "{}", case.name);
        // Columns never wrap; rows only when their children do not fit.
        if case.fits || case.root.direction == Direction::Column {
            assert_eq!(
                frames(Some(FlexWrap::Wrap)),
                default,
                "{}: wrap set",
                case.name
            );
        }
        if let Some(expect) = &case.expect {
            assert_eq!(&default[1..], &expect[..], "{}", case.name);
        }
    }
}

#[test]
fn children_wrap_onto_a_second_line_when_they_do_not_fit() {
    let (mut t, r, w, k) = in_column(wrap_row(100.0), &[boxed(30.0, 10.0); 5]);
    run(&mut t, r, (300.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 30.0, 10.0));
    assert_eq!(t.frame(k[1]), fr(30.0, 0.0, 30.0, 10.0));
    assert_eq!(t.frame(k[2]), fr(60.0, 0.0, 30.0, 10.0));
    assert_eq!(t.frame(k[3]), fr(0.0, 10.0, 30.0, 10.0));
    assert_eq!(t.frame(k[4]), fr(30.0, 10.0, 30.0, 10.0));
    assert_eq!(t.frame(w), fr(0.0, 0.0, 100.0, 20.0));
    // Children that fit stay on one line, laid out as without wrap.
    let (mut t, r, _, k) = in_column(wrap_row(100.0), &[boxed(50.0, 10.0); 2]);
    run(&mut t, r, (300.0, 500.0));
    assert_eq!(t.frame(k[1]), fr(50.0, 0.0, 50.0, 10.0));
}

#[test]
fn the_gap_applies_between_children_and_between_lines() {
    let style = LayoutStyle {
        gap: 10.0,
        ..wrap_row(100.0)
    };
    // 30 + 10 + 30 = 70 fits; a third (+ 10 + 30 = 110) does not.
    let (mut t, r, w, k) = in_column(style, &[boxed(30.0, 10.0); 5]);
    run(&mut t, r, (300.0, 500.0));
    let at: Vec<(f32, f32)> = k.iter().map(|&id| (t.frame(id).x, t.frame(id).y)).collect();
    assert_eq!(
        at,
        [
            (0.0, 0.0),
            (40.0, 0.0),
            (0.0, 20.0),
            (40.0, 20.0),
            (0.0, 40.0)
        ]
    );
    // Three lines of 10 dp and two gaps of 10 dp.
    assert_eq!(t.frame(w).h, 50.0);
}

#[test]
fn each_line_is_as_tall_as_its_tallest_child() {
    let auto_h = LayoutStyle {
        width: dp(30.0),
        ..Default::default()
    };
    let centered = LayoutStyle {
        align_self: Some(Align::Center),
        ..boxed(30.0, 10.0)
    };
    let end = LayoutStyle {
        align_self: Some(Align::End),
        ..boxed(30.0, 4.0)
    };
    let kids = [
        boxed(30.0, 10.0),
        boxed(30.0, 25.0),
        auto_h, // stretched to its line
        boxed(30.0, 20.0),
        centered,
        end,
    ];
    let (mut t, r, w, k) = in_column(wrap_row(100.0), &kids);
    run(&mut t, r, (300.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 30.0, 10.0));
    assert_eq!(t.frame(k[1]), fr(30.0, 0.0, 30.0, 25.0));
    assert_eq!(t.frame(k[2]), fr(60.0, 0.0, 30.0, 25.0));
    // The second line starts under the first's tallest child and is 20 dp tall.
    assert_eq!(t.frame(k[3]), fr(0.0, 25.0, 30.0, 20.0));
    assert_eq!(t.frame(k[4]), fr(30.0, 30.0, 30.0, 10.0));
    assert_eq!(t.frame(k[5]), fr(60.0, 41.0, 30.0, 4.0));
    assert_eq!(t.frame(w).h, 45.0);
}

#[test]
fn the_container_is_as_tall_as_its_lines() {
    let mut t = LayoutTree::new();
    let root = t.new_node(LayoutStyle::default(), false);
    let w = t.new_node(
        LayoutStyle {
            padding: Edges::all(5.0),
            gap: 4.0,
            ..wrap_row(110.0)
        },
        false,
    );
    // A box, then text too long for the line: on a line of its own, broken at the line's
    // 100 dp into three lines of 20 dp, then a short text.
    let b = t.new_node(boxed(30.0, 10.0), false);
    let long = t.new_node(LayoutStyle::default(), true);
    let short = t.new_node(LayoutStyle::default(), true);
    t.set_children(w, &[b, long, short]);
    t.set_children(root, &[w]);
    let mut text = FakeText::default();
    text.chars.extend([(long, 25), (short, 3)]);
    t.compute(root, (300.0, 500.0), &mut text);
    assert_eq!(t.frame(b), fr(5.0, 5.0, 30.0, 10.0));
    assert_eq!(t.frame(long), fr(5.0, 19.0, 100.0, 60.0));
    assert_eq!(t.frame(short), fr(5.0, 83.0, 30.0, 20.0));
    // Padding, 10 + 60 + 20 dp of lines and two 4 dp gaps.
    assert_eq!(
        t.frame(w),
        fr(0.0, 0.0, 110.0, 5.0 + 10.0 + 4.0 + 60.0 + 4.0 + 20.0 + 5.0)
    );
}

#[test]
fn a_child_wider_than_the_line_gets_its_own_line() {
    let wide = boxed(150.0, 20.0);
    let (mut t, r, w, k) = in_column(
        wrap_row(100.0),
        &[boxed(30.0, 10.0), wide, boxed(30.0, 10.0)],
    );
    run(&mut t, r, (300.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 30.0, 10.0));
    // Shrunk into the line, as an overflowing child is without wrap.
    assert_eq!(t.frame(k[1]), fr(0.0, 10.0, 100.0, 20.0));
    assert_eq!(t.frame(k[2]), fr(0.0, 30.0, 30.0, 10.0));
    assert_eq!(t.frame(w).h, 40.0);
    // One that cannot shrink overflows from the line start.
    let rigid = LayoutStyle {
        shrink: 0.0,
        ..wide
    };
    let (mut t, r, _, k) = in_column(
        wrap_row(100.0),
        &[boxed(30.0, 10.0), rigid, boxed(30.0, 10.0)],
    );
    run(&mut t, r, (300.0, 500.0));
    assert_eq!(t.frame(k[1]), fr(0.0, 10.0, 150.0, 20.0));
    assert_eq!(t.frame(k[2]), fr(0.0, 30.0, 30.0, 10.0));
}

#[test]
fn grow_and_justify_apply_per_line() {
    let growing = LayoutStyle {
        grow: 1.0,
        ..boxed(30.0, 10.0)
    };
    let (mut t, r, _, k) = in_column(wrap_row(100.0), &[growing; 5]);
    run(&mut t, r, (300.0, 500.0));
    // Three share the first line's 10 dp of free space, two the second line's 40 dp.
    let w = 30.0 + 10.0 / 3.0;
    assert_eq!(t.frame(k[0]).w, w);
    assert_eq!(t.frame(k[2]).x + t.frame(k[2]).w, 100.0);
    assert_eq!(t.frame(k[3]), fr(0.0, 10.0, 50.0, 10.0));
    assert_eq!(t.frame(k[4]), fr(50.0, 10.0, 50.0, 10.0));

    let xs = |j: Justify| {
        let style = LayoutStyle {
            justify: j,
            ..wrap_row(100.0)
        };
        let (mut t, r, _, k) = in_column(style, &[boxed(30.0, 10.0); 5]);
        run(&mut t, r, (300.0, 500.0));
        k.iter().map(|&id| t.frame(id).x).collect::<Vec<_>>()
    };
    assert_eq!(xs(Justify::Center), [5.0, 35.0, 65.0, 20.0, 50.0]);
    assert_eq!(xs(Justify::End), [10.0, 40.0, 70.0, 40.0, 70.0]);
    assert_eq!(xs(Justify::SpaceBetween), [0.0, 35.0, 70.0, 0.0, 70.0]);
}

#[test]
fn wrap_with_zero_or_negative_or_nan_width_does_not_panic_or_loop() {
    let nan = f32::NAN;
    let inf = f32::INFINITY;
    let widths = [
        Dimension::Dp(0.0),
        Dimension::Dp(-5.0),
        Dimension::Dp(nan),
        Dimension::Dp(inf),
        Dimension::Percent(nan),
        Dimension::Auto,
    ];
    let kids = [
        boxed(30.0, 10.0),
        boxed(0.0, 0.0),
        boxed(nan, nan),
        boxed(-3.0, 5.0),
        boxed(inf, 1.0e30),
        LayoutStyle {
            grow: inf,
            gap: nan,
            ..Default::default()
        },
    ];
    for width in widths {
        for gap in [0.0, -2.0, nan, inf] {
            let style = LayoutStyle {
                width,
                gap,
                padding: Edges::all(nan),
                ..wrap_row(0.0)
            };
            for avail in [
                (0.0, 0.0),
                (-5.0, -5.0),
                (nan, nan),
                (inf, inf),
                (100.0, 100.0),
            ] {
                let (mut t, r, w, k) = in_column(style, &kids);
                run(&mut t, r, avail);
                for id in [r, w].into_iter().chain(k.iter().copied()) {
                    let f = t.frame(id);
                    assert!(
                        [f.x, f.y, f.w, f.h].iter().all(|v| v.is_finite())
                            && f.w >= 0.0
                            && f.h >= 0.0,
                        "{f:?} for width {width:?}, gap {gap}, avail {avail:?}"
                    );
                }
            }
        }
    }
    // A zero-width line: every child with any width is on a line of its own.
    let (mut t, r, _, k) = in_column(wrap_row(0.0), &[boxed(30.0, 10.0); 3]);
    run(&mut t, r, (100.0, 100.0));
    let ys: Vec<f32> = k.iter().map(|&id| t.frame(id).y).collect();
    assert_eq!(ys, [0.0, 10.0, 20.0]);
}

#[test]
fn ten_thousand_children_wrap_in_linear_time() {
    const N: usize = 10_000;
    let mut t = LayoutTree::new();
    let root = t.new_node(LayoutStyle::default(), false);
    let w = t.new_node(
        LayoutStyle {
            direction: Direction::Row,
            wrap: FlexWrap::Wrap,
            ..Default::default()
        },
        false,
    );
    let leaves: Vec<NodeId> = (0..N)
        .map(|_| t.new_node(LayoutStyle::default(), true))
        .collect();
    t.set_children(w, &leaves);
    t.set_children(root, &[w]);
    let mut text = FakeText::default();
    // 3 characters: 30 dp wide, 20 dp tall; 33 to a 1,000 dp line.
    text.chars.extend(leaves.iter().map(|&l| (l, 3)));
    t.compute(root, (1000.0, MAX_DP), &mut text);
    // Each layout breaks the row a few times over (measure, flow, placement), each time
    // looking at every child about once: a scan that started again for every line would
    // look at about N² / 66 of them.
    assert!(
        t.line_steps <= 16 * N,
        "{} line-break steps for {N} children",
        t.line_steps
    );
    assert!(
        text.calls <= 8 * N,
        "{} measure calls for {N} children",
        text.calls
    );
    let lines = N.div_ceil(33);
    assert_eq!(t.frame(w).h, 20.0 * lines as f32);
    assert_eq!(t.frame(leaves[32]), fr(960.0, 0.0, 30.0, 20.0));
    assert_eq!(t.frame(leaves[33]), fr(0.0, 20.0, 30.0, 20.0));
    assert_eq!(
        t.frame(leaves[N - 1]),
        fr(
            30.0 * ((N - 1) % 33) as f32,
            20.0 * (lines - 1) as f32,
            30.0,
            20.0
        )
    );
    // A clean pass measures nothing and breaks no lines.
    let (calls, steps) = (text.calls, t.line_steps);
    t.compute(root, (1000.0, MAX_DP), &mut text);
    assert_eq!((text.calls, t.line_steps), (calls, steps));
}

#[test]
fn a_wrapping_row_in_a_column_pushes_what_follows_down() {
    let mut t = LayoutTree::new();
    let root = t.new_node(LayoutStyle::default(), false);
    // A card: padded, as tall as its content.
    let card = t.new_node(
        LayoutStyle {
            padding: Edges::all(8.0),
            gap: 6.0,
            ..Default::default()
        },
        false,
    );
    let w = t.new_node(
        LayoutStyle {
            direction: Direction::Row,
            wrap: FlexWrap::Wrap,
            ..Default::default()
        },
        false,
    );
    let kids: Vec<NodeId> = (0..5)
        .map(|_| t.new_node(boxed(30.0, 10.0), false))
        .collect();
    let after = t.new_node(boxed(20.0, 10.0), false);
    let below = t.new_node(boxed(20.0, 10.0), false);
    t.set_children(w, &kids);
    t.set_children(card, &[w, after]);
    t.set_children(root, &[card, below]);
    // 116 dp: a 100 dp line, three to a line, two lines.
    run(&mut t, root, (116.0, 500.0));
    assert_eq!(t.frame(w), fr(8.0, 8.0, 100.0, 20.0));
    assert_eq!(t.frame(after).y, 8.0 + 20.0 + 6.0);
    assert_eq!(t.frame(card).h, 8.0 + 20.0 + 6.0 + 10.0 + 8.0);
    assert_eq!(t.frame(below).y, t.frame(card).h);
    // Narrower: two to a line, three lines; the card grows and what follows moves down.
    run(&mut t, root, (76.0, 500.0));
    assert_eq!(t.frame(w), fr(8.0, 8.0, 60.0, 30.0));
    assert_eq!(t.frame(kids[4]), fr(0.0, 20.0, 30.0, 10.0));
    assert_eq!(t.frame(after).y, 8.0 + 30.0 + 6.0);
    assert_eq!(t.frame(card).h, 8.0 + 30.0 + 6.0 + 10.0 + 8.0);
    assert_eq!(t.frame(below).y, t.frame(card).h);
}

#[test]
fn a_column_with_wrap_set_is_laid_out_as_today() {
    let frames = |wrap: FlexWrap| {
        let col = LayoutStyle {
            wrap,
            gap: 5.0,
            ..boxed(100.0, 50.0)
        };
        let kids = [boxed(30.0, 30.0), boxed(30.0, 30.0), boxed(40.0, 20.0)];
        let (mut t, r, k) = tree_with(col, &kids);
        run(&mut t, r, (300.0, 300.0));
        k.iter().map(|&id| t.frame(id)).collect::<Vec<_>>()
    };
    let today = frames(FlexWrap::NoWrap);
    // Overflowing children shrink in one column; nothing moves to a second one.
    assert!(today.iter().all(|f| f.x == 0.0), "{today:?}");
    assert_eq!(frames(FlexWrap::Wrap), today);
}

#[test]
fn a_wrapping_row_taller_than_its_lines_shares_the_rest_between_them() {
    let style = LayoutStyle {
        height: dp(100.0),
        gap: 10.0,
        align_items: Align::Start,
        ..wrap_row(100.0)
    };
    let auto_h = LayoutStyle {
        width: dp(30.0),
        align_self: Some(Align::Stretch),
        ..Default::default()
    };
    // Two to a line. Two lines of 10 dp and a 10 dp gap leave 70 dp: 35 dp more for each.
    let kids = [
        boxed(30.0, 10.0),
        boxed(30.0, 10.0),
        auto_h,
        boxed(30.0, 10.0),
    ];
    let (mut t, r, _, k) = in_column(style, &kids);
    run(&mut t, r, (300.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 30.0, 10.0));
    assert_eq!(t.frame(k[1]), fr(40.0, 0.0, 30.0, 10.0));
    assert_eq!(
        t.frame(k[2]),
        fr(0.0, 55.0, 30.0, 45.0),
        "stretched to its line"
    );
    assert_eq!(t.frame(k[3]), fr(40.0, 55.0, 30.0, 10.0));
    // Children that fit on one line are laid out exactly as without wrap.
    let one_line = |wrap: FlexWrap| {
        let style = LayoutStyle {
            wrap,
            gap: 0.0,
            align_items: Align::Center,
            ..style
        };
        // The last child is taller than the row: the line is still the row's 100 dp.
        let kids = [
            boxed(30.0, 10.0),
            auto_h,
            boxed(30.0, 20.0),
            boxed(10.0, 150.0),
        ];
        let (mut t, r, _, k) = in_column(style, &kids);
        run(&mut t, r, (300.0, 500.0));
        k.iter().map(|&id| t.frame(id)).collect::<Vec<_>>()
    };
    let today = one_line(FlexWrap::NoWrap);
    assert_eq!(today[0], fr(0.0, 45.0, 30.0, 10.0));
    assert_eq!(today[1], fr(30.0, 0.0, 30.0, 100.0));
    assert_eq!(today[2], fr(60.0, 40.0, 30.0, 20.0));
    assert_eq!(one_line(FlexWrap::Wrap), today);
}

#[test]
fn children_that_fit_exactly_do_not_wrap() {
    // A wrapping row as wide as its content (fit-content, in a column that does not stretch
    // it): its width goes from content to border box and back, which can lose an ulp, and the
    // children must still share one line. Seeded fractional widths and paddings.
    let mut rng = Lcg(0x0f17_c0de);
    for _ in 0..500 {
        let n = 2 + (rng.next() * 6.0) as usize;
        let pad = (rng.next() * 40.0) as f32;
        let gap = (rng.next() * 12.0) as f32;
        let column = LayoutStyle {
            align_items: Align::Start,
            ..Default::default()
        };
        let style = LayoutStyle {
            direction: Direction::Row,
            wrap: FlexWrap::Wrap,
            gap,
            padding: Edges {
                start: pad,
                end: pad * 0.7,
                ..Edges::all(1.0)
            },
            ..Default::default()
        };
        let kids: Vec<LayoutStyle> = (0..n)
            .map(|_| boxed(1.0 + (rng.next() * 150.0) as f32, 10.0))
            .collect();
        let mut t = LayoutTree::new();
        let root = t.new_node(column, false);
        let w = t.new_node(style, false);
        let ids: Vec<NodeId> = kids.iter().map(|s| t.new_node(*s, false)).collect();
        t.set_children(w, &ids);
        t.set_children(root, &[w]);
        run(&mut t, root, (2000.0, 500.0));
        for &id in &ids {
            assert_eq!(t.frame(id).y, 1.0, "{kids:?} with padding {pad}, gap {gap}");
        }
        assert_eq!(t.frame(w).h, 12.0);
    }
}

// Fix round 1: the measure pass breaks lines at the width the layout pass gives the row.

/// `w`, a wrapping row with no definite height, and `next`, the sibling after it in a column
/// with gap `gap`: the row was measured with the lines it was laid out with. Its height is that
/// of its lines (no child runs past it, the lowest one reaches its bottom), and the sibling
/// starts right under it.
fn assert_measured_as_laid_out(t: &LayoutTree, w: NodeId, kids: &[NodeId], next: NodeId, gap: f32) {
    let row = t.frame(w);
    let bottom = kids
        .iter()
        .map(|&k| t.frame(k).y + t.frame(k).h)
        .fold(0.0, f32::max);
    for &k in kids {
        let f = t.frame(k);
        assert!(f.y + f.h <= row.h, "{f:?} runs past the row {row:?}");
    }
    assert_eq!(bottom, row.h, "the row is as tall as its lines: {row:?}");
    assert_eq!(t.frame(next).y, row.y + row.h + gap);
}

/// A column `width` dp wide with `padding`, holding a wrapping row (auto size, gap `gap`) of
/// `kids` and a 10 dp box after it; returns the tree, the row, its children and the box.
fn wrapped_in_column(
    width: f32,
    padding: f32,
    gap: f32,
    kids: &[LayoutStyle],
) -> (LayoutTree, NodeId, Vec<NodeId>, NodeId) {
    let mut t = LayoutTree::new();
    let root = t.new_node(
        LayoutStyle {
            padding: Edges::all(padding),
            ..Default::default()
        },
        false,
    );
    let w = t.new_node(
        LayoutStyle {
            direction: Direction::Row,
            wrap: FlexWrap::Wrap,
            gap,
            ..Default::default()
        },
        false,
    );
    let ids: Vec<NodeId> = kids.iter().map(|s| t.new_node(*s, false)).collect();
    let next = t.new_node(boxed(20.0, 10.0), false);
    t.set_children(w, &ids);
    t.set_children(root, &[w, next]);
    run(&mut t, root, (width, 500.0));
    (t, w, ids, next)
}

fn pct_box(p: f32) -> LayoutStyle {
    LayoutStyle {
        width: Dimension::Percent(p),
        height: dp(10.0),
        ..Default::default()
    }
}

#[test]
fn percentage_children_wrap_the_same_in_measure_and_layout() {
    // Four halves of a 200 dp row: two lines of two.
    let (t, w, k, next) = wrapped_in_column(200.0, 0.0, 0.0, &[pct_box(50.0); 4]);
    assert_eq!(t.frame(w), fr(0.0, 0.0, 200.0, 20.0));
    assert_eq!(t.frame(k[1]), fr(100.0, 0.0, 100.0, 10.0));
    assert_eq!(t.frame(k[3]), fr(100.0, 10.0, 100.0, 10.0));
    assert_eq!(t.frame(next).y, 20.0);
    assert_measured_as_laid_out(&t, w, &k, next, 0.0);

    // With a 10 dp gap two halves no longer fit: four lines and three gaps.
    let (t, w, k, next) = wrapped_in_column(200.0, 0.0, 10.0, &[pct_box(50.0); 4]);
    assert_eq!(t.frame(w).h, 4.0 * 10.0 + 3.0 * 10.0);
    assert_measured_as_laid_out(&t, w, &k, next, 0.0);

    // Three thirds just over 100 % together, then a whole: three lines.
    let kids = [
        pct_box(33.34),
        pct_box(33.34),
        pct_box(33.34),
        pct_box(100.0),
    ];
    let (t, w, k, next) = wrapped_in_column(200.0, 0.0, 0.0, &kids);
    assert_eq!(t.frame(w).h, 30.0);
    assert_eq!(t.frame(k[3]), fr(0.0, 20.0, 200.0, 10.0));
    assert_measured_as_laid_out(&t, w, &k, next, 0.0);

    // In a padded parent the percentages are of the row's 176 dp.
    let (t, w, k, next) = wrapped_in_column(200.0, 12.0, 0.0, &[pct_box(50.0); 4]);
    assert_eq!(t.frame(w), fr(12.0, 12.0, 176.0, 20.0));
    assert_eq!(t.frame(k[1]), fr(88.0, 0.0, 88.0, 10.0));
    assert_measured_as_laid_out(&t, w, &k, next, 0.0);
}

#[test]
fn a_wrapping_row_is_measured_at_its_min_and_max_width() {
    // Not stretched, offered 100 dp, but at least 200 dp wide: two 90 dp boxes to a line.
    let mut t = LayoutTree::new();
    let root = t.new_node(
        LayoutStyle {
            align_items: Align::Start,
            ..Default::default()
        },
        false,
    );
    let w = t.new_node(
        LayoutStyle {
            width: Dimension::Auto,
            min_width: dp(200.0),
            ..wrap_row(0.0)
        },
        false,
    );
    let k: Vec<NodeId> = (0..4)
        .map(|_| t.new_node(boxed(90.0, 10.0), false))
        .collect();
    let next = t.new_node(boxed(20.0, 10.0), false);
    t.set_children(w, &k);
    t.set_children(root, &[w, next]);
    run(&mut t, root, (100.0, 500.0));
    assert_eq!(t.frame(w), fr(0.0, 0.0, 200.0, 20.0));
    assert_eq!(t.frame(k[1]), fr(90.0, 0.0, 90.0, 10.0));
    assert_measured_as_laid_out(&t, w, &k, next, 0.0);

    // Measured with no width offered (a column inside a row), but at most 150 dp wide: two
    // 60 dp boxes to a line, and the column is as tall as those two lines. (A guard: a
    // narrower width was already right, as `max_width` caps the width offered and the row
    // parent measures the column's height again at its width.)
    let mut t = LayoutTree::new();
    let root = t.new_node(LayoutStyle::default(), false);
    let outer = t.new_node(
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Start,
            ..Default::default()
        },
        false,
    );
    let col = t.new_node(LayoutStyle::default(), false);
    let w = t.new_node(
        LayoutStyle {
            width: Dimension::Auto,
            max_width: dp(150.0),
            ..wrap_row(0.0)
        },
        false,
    );
    let k: Vec<NodeId> = (0..4)
        .map(|_| t.new_node(boxed(60.0, 10.0), false))
        .collect();
    let next = t.new_node(boxed(20.0, 10.0), false);
    t.set_children(w, &k);
    t.set_children(col, &[w, next]);
    t.set_children(outer, &[col]);
    t.set_children(root, &[outer]);
    run(&mut t, root, (400.0, 500.0));
    assert_eq!(t.frame(w), fr(0.0, 0.0, 150.0, 20.0));
    assert_measured_as_laid_out(&t, w, &k, next, 0.0);
    assert_eq!(t.frame(col).h, 30.0, "the row's two lines and the box");
}

// Fix round 2: a fit-content wrapping row whose children fit on one line is measured as without
// wrap.

/// The places a fit-content row goes: a centred column, a start-aligned column, and a row
/// (where it is a main-axis item, measured with no width offered).
const FIT_CONTENT_PARENTS: [(&str, Direction, Align); 3] = [
    ("centred column", Direction::Column, Align::Center),
    ("start-aligned column", Direction::Column, Align::Start),
    ("row", Direction::Row, Align::Start),
];

/// A 200 × 500 dp parent (`direction`, `align`) holding a row with `wrap` whose children are
/// `kids` (a `Some(chars)` is a text leaf of that many characters, 25 % wide) and a 20 × 10 dp
/// box after it. Returns every frame: the parent, the row, its children and the box.
fn fit_content_frames(
    direction: Direction,
    align: Align,
    wrap: FlexWrap,
    kids: &[(LayoutStyle, Option<usize>)],
) -> Vec<LayoutFrame> {
    let mut t = LayoutTree::new();
    let root = t.new_node(
        LayoutStyle {
            direction,
            align_items: align,
            ..Default::default()
        },
        false,
    );
    let w = t.new_node(
        LayoutStyle {
            direction: Direction::Row,
            wrap,
            ..Default::default()
        },
        false,
    );
    let mut text = FakeText::default();
    let ids: Vec<NodeId> = kids
        .iter()
        .map(|&(style, chars)| {
            let id = t.new_node(style, chars.is_some());
            if let Some(n) = chars {
                text.chars.insert(id, n);
            }
            id
        })
        .collect();
    let next = t.new_node(boxed(20.0, 10.0), false);
    t.set_children(w, &ids);
    t.set_children(root, &[w, next]);
    t.compute(root, (200.0, 500.0), &mut text);
    std::iter::once(root)
        .chain([w])
        .chain(ids)
        .chain([next])
        .map(|id| t.frame(id))
        .collect()
}

#[test]
fn a_fit_content_wrapping_row_whose_children_fit_matches_no_wrap() {
    let kids = [(pct_box(25.0), None), (pct_box(25.0), None)];
    for (name, direction, align) in FIT_CONTENT_PARENTS {
        let plain = fit_content_frames(direction, align, FlexWrap::NoWrap, &kids);
        let wrapped = fit_content_frames(direction, align, FlexWrap::Wrap, &kids);
        assert_eq!(wrapped, plain, "{name}");
        // Sized to content, percentages count as `Auto`: an empty row, one 10 dp line.
        assert_eq!((plain[1].w, plain[1].h), (0.0, 10.0), "{name}");
    }
}

#[test]
fn a_fit_content_wrapping_row_holds_a_width_dependent_child_as_without_wrap() {
    // Text whose height grows as it narrows: six characters, 25 % wide.
    let leaf = LayoutStyle {
        width: Dimension::Percent(25.0),
        ..Default::default()
    };
    let kids = [(pct_box(25.0), None), (leaf, Some(6))];
    for (name, direction, align) in FIT_CONTENT_PARENTS {
        let plain = fit_content_frames(direction, align, FlexWrap::NoWrap, &kids);
        let wrapped = fit_content_frames(direction, align, FlexWrap::Wrap, &kids);
        assert_eq!(wrapped, plain, "{name}");
        // The height the row reserved holds every child at its laid-out size, and the box
        // after it starts below it.
        let row = wrapped[1];
        for f in &wrapped[2..4] {
            assert!(
                f.x + f.w <= row.w && f.y + f.h <= row.h,
                "{name}: {f:?} in {row:?}"
            );
        }
        let next = wrapped[4];
        if direction == Direction::Column {
            assert_eq!(next.y, row.y + row.h, "{name}");
        } else {
            assert_eq!(next.x, row.x + row.w, "{name}");
        }
    }
}

/// O-11: an absolute child with an automatic height and no bottom inset is as tall as its
/// content, as in CSS, wherever it sits: below its parent, or partly past its bottom.
#[test]
fn absolute_auto_height_without_bottom_overflows_its_parent() {
    let below = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(120.0),
            start: Some(0.0),
            ..Offsets::default()
        },
        ..Default::default()
    };
    let past_bottom = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(90.0),
            start: Some(0.0),
            ..Offsets::default()
        },
        ..Default::default()
    };
    let content = boxed(40.0, 30.0);
    let mut t = LayoutTree::new();
    let r = t.new_node(boxed(100.0, 100.0), false);
    let a = t.new_node(below, false);
    let b = t.new_node(past_bottom, false);
    let (ac, bc) = (t.new_node(content, false), t.new_node(content, false));
    t.set_children(a, &[ac]);
    t.set_children(b, &[bc]);
    t.set_children(r, &[a, b]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(a), fr(0.0, 120.0, 40.0, 30.0), "below its parent");
    assert_eq!(
        t.frame(b),
        fr(0.0, 90.0, 40.0, 30.0),
        "partly past its bottom"
    );
    assert_eq!(
        t.frame(r),
        fr(0.0, 0.0, 100.0, 100.0),
        "the parent keeps its size"
    );
}

/// With a bottom inset too, the space between the insets still limits an automatic height.
#[test]
fn absolute_auto_height_stretches_between_top_and_bottom() {
    let between = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(80.0),
            bottom: Some(0.0),
            start: Some(0.0),
            ..Offsets::default()
        },
        ..Default::default()
    };
    let mut t = LayoutTree::new();
    let r = t.new_node(boxed(100.0, 100.0), false);
    let a = t.new_node(between, false);
    let c = t.new_node(boxed(40.0, 30.0), false);
    t.set_children(a, &[c]);
    t.set_children(r, &[a]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(a), fr(0.0, 80.0, 40.0, 20.0));
}

/// A box with no size of its own and `ratio` (width over height).
fn ratio(ratio: f32) -> LayoutStyle {
    LayoutStyle {
        aspect_ratio: Some(ratio),
        ..Default::default()
    }
}

#[test]
fn a_set_width_gives_the_height() {
    let kid = LayoutStyle {
        width: dp(160.0),
        ..ratio(16.0 / 9.0)
    };
    let (mut t, r, k) = tree_with(boxed(400.0, 400.0), &[kid]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 160.0, 90.0));
    // As a row's child too: the width is its main size there.
    let (mut t, r, k) = tree_with(row(400.0, 400.0), &[kid]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 160.0, 90.0));
}

#[test]
fn a_set_height_gives_the_width() {
    // A column stretches its children across by default; a box with a ratio takes its
    // width from its height instead.
    let kid = LayoutStyle {
        height: dp(90.0),
        ..ratio(2.0)
    };
    let (mut t, r, k) = tree_with(boxed(400.0, 400.0), &[kid]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 180.0, 90.0));
}

#[test]
fn a_ratio_box_is_not_stretched_across() {
    // In a row of a definite height the cross size follows the ratio, not the line (CSS
    // flexbox would stretch it and ignore the ratio).
    let kid = LayoutStyle {
        width: dp(100.0),
        ..ratio(1.0)
    };
    let (mut t, r, k) = tree_with(row(300.0, 200.0), &[kid]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 100.0, 100.0));
}

#[test]
fn a_stretched_width_gives_the_height() {
    let (mut t, r, k) = tree_with(boxed(300.0, 600.0), &[ratio(3.0), boxed(10.0, 10.0)]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 300.0, 100.0));
    assert_eq!(t.frame(k[1]), fr(0.0, 100.0, 10.0, 10.0));

    // One level down, in a column with no size of its own: measured as it is laid out, so the
    // column is as tall as the box and what follows it moves down.
    let mut t = LayoutTree::new();
    let r = t.new_node(boxed(300.0, 600.0), false);
    let column = t.new_node(LayoutStyle::default(), false);
    let kid = t.new_node(ratio(3.0), false);
    let after = t.new_node(boxed(10.0, 10.0), false);
    t.set_children(column, &[kid]);
    t.set_children(r, &[column, after]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(column), fr(0.0, 0.0, 300.0, 100.0));
    assert_eq!(t.frame(kid), fr(0.0, 0.0, 300.0, 100.0));
    assert_eq!(t.frame(after), fr(0.0, 100.0, 10.0, 10.0));
}

#[test]
fn a_grown_width_gives_the_height() {
    let kid = LayoutStyle {
        grow: 1.0,
        ..ratio(2.0)
    };
    let (mut t, r, k) = tree_with(row(300.0, 400.0), &[kid]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 300.0, 150.0));
}

#[test]
fn both_sides_set_ignore_the_ratio() {
    let kid = LayoutStyle {
        aspect_ratio: Some(16.0 / 9.0),
        ..boxed(50.0, 20.0)
    };
    let (mut t, r, k) = tree_with(boxed(400.0, 400.0), &[kid]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 50.0, 20.0));
}

#[test]
fn the_ratio_respects_min_and_max() {
    let capped = LayoutStyle {
        width: dp(200.0),
        max_height: dp(50.0),
        ..ratio(1.0)
    };
    let raised = LayoutStyle {
        width: dp(200.0),
        min_height: dp(300.0),
        ..ratio(1.0)
    };
    let narrow = LayoutStyle {
        height: dp(100.0),
        max_width: dp(120.0),
        ..ratio(2.0)
    };
    let (mut t, r, k) = tree_with(boxed(400.0, 800.0), &[capped, raised, narrow]);
    run(&mut t, r, (500.0, 900.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 200.0, 50.0));
    assert_eq!(t.frame(k[1]), fr(0.0, 50.0, 200.0, 300.0));
    assert_eq!(t.frame(k[2]), fr(0.0, 350.0, 120.0, 100.0));
    // In a row the height is the cross size, which no flex step clamps: the ratio's own
    // clamp holds it.
    let (mut t, r, k) = tree_with(row(400.0, 400.0), &[capped]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 200.0, 50.0));
}

#[test]
fn no_definite_side_takes_the_content_width() {
    // Aligned `Center` with no size: the width comes from the content, the height follows.
    let column = LayoutStyle {
        align_items: Align::Center,
        ..boxed(400.0, 400.0)
    };
    let mut t = LayoutTree::new();
    let r = t.new_node(column, false);
    let kid = t.new_node(ratio(2.0), false);
    let content = t.new_node(boxed(80.0, 10.0), false);
    t.set_children(kid, &[content]);
    t.set_children(r, &[kid]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(kid), fr(160.0, 0.0, 80.0, 40.0));
}

#[test]
fn a_ratio_box_takes_the_cross_space_offered() {
    // A row sized by its content, aligned `Start` in a row 100 dp tall: the ratio box takes
    // the 100 dp offered to the inner row, which grows to hold it.
    let inner = LayoutStyle {
        direction: Direction::Row,
        align_self: Some(Align::Start),
        ..Default::default()
    };
    let mut t = LayoutTree::new();
    let r = t.new_node(row(300.0, 100.0), false);
    let w = t.new_node(inner, false);
    let fixed = t.new_node(boxed(20.0, 20.0), false);
    let kid = t.new_node(ratio(1.0), false);
    t.set_children(w, &[fixed, kid]);
    t.set_children(r, &[w]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(w), fr(0.0, 0.0, 120.0, 100.0));
    assert_eq!(t.frame(kid), fr(20.0, 0.0, 100.0, 100.0));
}

#[test]
fn a_nan_or_zero_ratio_is_cleaned_away() {
    for bad in [f32::NAN, 0.0, -2.0, f32::INFINITY, f32::NEG_INFINITY] {
        let kid = LayoutStyle {
            width: dp(100.0),
            align_self: Some(Align::Start),
            ..ratio(bad)
        };
        let (mut t, r, k) = tree_with(boxed(400.0, 400.0), &[kid]);
        run(&mut t, r, (500.0, 500.0));
        let kept = t.node(k[0]).expect("live").style.aspect_ratio;
        assert_eq!(kept, None, "{bad} is cleaned to no ratio");
        assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 100.0, 0.0), "{bad}: no ratio");
    }
}

#[test]
fn a_tiny_ratio_caps_height_at_max_dp() {
    // 100 / 1e-30 is past `f32`'s range: the height is held to the largest size, not 0.
    let kid = LayoutStyle {
        width: dp(100.0),
        ..ratio(1e-30)
    };
    let huge = LayoutStyle {
        width: dp(100.0),
        ..ratio(1e30)
    };
    // In a row, so the height is the cross size and no shrink applies to it.
    let (mut t, r, k) = tree_with(row(500.0, 500.0), &[kid, huge]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 100.0, MAX_DP));
    let thin = t.frame(k[1]).h;
    assert!(
        thin > 0.0 && thin < 1e-20,
        "a huge ratio gives a thin box: {thin}"
    );
}

#[test]
fn a_ratio_in_a_wrapping_row() {
    let wrap = LayoutStyle {
        direction: Direction::Row,
        wrap: FlexWrap::Wrap,
        width: dp(250.0),
        gap: 10.0,
        ..Default::default()
    };
    let kid = LayoutStyle {
        width: dp(100.0),
        ..ratio(2.0)
    };
    let mut t = LayoutTree::new();
    let r = t.new_node(boxed(400.0, 400.0), false);
    let w = t.new_node(wrap, false);
    let kids: Vec<NodeId> = (0..3).map(|_| t.new_node(kid, false)).collect();
    t.set_children(w, &kids);
    t.set_children(r, &[w]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(
        t.frame(w),
        fr(0.0, 0.0, 250.0, 110.0),
        "two lines of 50 and a gap"
    );
    assert_eq!(t.frame(kids[0]), fr(0.0, 0.0, 100.0, 50.0));
    assert_eq!(t.frame(kids[1]), fr(110.0, 0.0, 100.0, 50.0));
    assert_eq!(t.frame(kids[2]), fr(0.0, 60.0, 100.0, 50.0));
}

#[test]
fn a_ratio_box_overflows_its_parent() {
    // Grown to the row's 300 dp, a box half as wide as it is tall is 600 dp tall in a row
    // 200 dp tall.
    let kid = LayoutStyle {
        grow: 1.0,
        ..ratio(0.5)
    };
    let (mut t, r, k) = tree_with(row(300.0, 200.0), &[kid]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 300.0, 600.0));
}

#[test]
fn a_wrapping_row_offers_its_own_cross_space() {
    // Ratio boxes with no size in a wrapping row 100 dp tall each take the row's 100 dp, not
    // their line's: the second line runs past the row's bottom.
    let wrap = LayoutStyle {
        wrap: FlexWrap::Wrap,
        gap: 10.0,
        ..row(250.0, 100.0)
    };
    let mut t = LayoutTree::new();
    let r = t.new_node(boxed(400.0, 400.0), false);
    let w = t.new_node(wrap, false);
    let kids: Vec<NodeId> = (0..3).map(|_| t.new_node(ratio(1.0), false)).collect();
    t.set_children(w, &kids);
    t.set_children(r, &[w]);
    run(&mut t, r, (500.0, 500.0));
    assert_eq!(t.frame(w), fr(0.0, 0.0, 250.0, 100.0));
    assert_eq!(t.frame(kids[0]), fr(0.0, 0.0, 100.0, 100.0));
    assert_eq!(t.frame(kids[1]), fr(110.0, 0.0, 100.0, 100.0));
    assert_eq!(t.frame(kids[2]), fr(0.0, 110.0, 100.0, 100.0));
}

/// A column 400 by 800 holding a row with no size of its own (styled `inner`) that holds
/// `kids`, then a box 10 by 10. Returns the tree, the row, the row's children and the box.
fn ratio_row_then_box(
    inner: LayoutStyle,
    kids: &[LayoutStyle],
) -> (LayoutTree, NodeId, Vec<NodeId>, NodeId) {
    let mut t = LayoutTree::new();
    let r = t.new_node(boxed(400.0, 800.0), false);
    let w = t.new_node(inner, false);
    let ids: Vec<NodeId> = kids.iter().map(|s| t.new_node(*s, false)).collect();
    let after = t.new_node(boxed(10.0, 10.0), false);
    t.set_children(w, &ids);
    t.set_children(r, &[w, after]);
    run(&mut t, r, (500.0, 900.0));
    (t, w, ids, after)
}

/// A row with no size of its own.
fn content_row() -> LayoutStyle {
    LayoutStyle {
        direction: Direction::Row,
        ..Default::default()
    }
}

#[test]
fn growing_ratio_boxes_give_their_row_its_height() {
    // The column stretches the row to 400 dp, the boxes grow to 200 dp each: the row is
    // measured at that width, so it is as tall as its boxes and the box after it moves down.
    let grown = LayoutStyle {
        grow: 1.0,
        ..ratio(1.0)
    };
    let (t, w, k, after) = ratio_row_then_box(content_row(), &[grown, grown]);
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 200.0, 200.0));
    assert_eq!(t.frame(k[1]), fr(200.0, 0.0, 200.0, 200.0));
    assert_eq!(t.frame(w), fr(0.0, 0.0, 400.0, 200.0));
    assert_eq!(t.frame(after), fr(0.0, 200.0, 10.0, 10.0));

    let (t, w, k, after) = ratio_row_then_box(content_row(), &[grown]);
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 400.0, 400.0), "one box");
    assert_eq!(t.frame(w), fr(0.0, 0.0, 400.0, 400.0));
    assert_eq!(t.frame(after), fr(0.0, 400.0, 10.0, 10.0));
}

#[test]
fn a_percentage_ratio_box_gives_its_row_its_height() {
    let half = LayoutStyle {
        width: Dimension::Percent(50.0),
        ..ratio(1.0)
    };
    let (t, w, k, after) = ratio_row_then_box(content_row(), &[half]);
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 200.0, 200.0));
    assert_eq!(t.frame(w), fr(0.0, 0.0, 400.0, 200.0));
    assert_eq!(t.frame(after), fr(0.0, 200.0, 10.0, 10.0));
}

#[test]
fn a_content_sized_row_does_not_grow_ratio_boxes() {
    // Aligned `Start`, the row is not stretched: it stays as wide as its content (nothing),
    // so the boxes have no width to grow into, and measure and layout agree on it.
    let start = LayoutStyle {
        align_self: Some(Align::Start),
        ..content_row()
    };
    let grown = LayoutStyle {
        grow: 1.0,
        ..ratio(1.0)
    };
    let (t, w, k, after) = ratio_row_then_box(start, &[grown, grown]);
    assert_eq!(t.frame(w), fr(0.0, 0.0, 0.0, 0.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 0.0, 0.0));
    assert_eq!(t.frame(after), fr(0.0, 0.0, 10.0, 10.0));
}

/// The image widget's box: a ratio, no grow, stretched across its parent.
fn picture() -> LayoutStyle {
    LayoutStyle {
        align_self: Some(Align::Stretch),
        ..ratio(1.0)
    }
}

/// A tree of [`cells_of`], laid out once.
struct Cells {
    t: LayoutTree,
    root: NodeId,
    /// The box with no size of its own that holds the cells.
    inner: NodeId,
    cells: Vec<NodeId>,
    /// One box in each cell.
    pics: Vec<NodeId>,
    /// The 10 by 10 box after `inner`.
    after: NodeId,
}

/// A root `root` holding a box with no size of its own (styled `inner`) that holds three
/// cells (styled `cell`), each holding a [`picture`], then a box 10 by 10, laid out once.
fn cells_of_pictures(root: LayoutStyle, inner: LayoutStyle, cell: LayoutStyle) -> Cells {
    cells_of(root, inner, cell, picture())
}

/// [`cells_of_pictures`] with `pic` in place of the picture.
fn cells_of(root: LayoutStyle, inner: LayoutStyle, cell: LayoutStyle, pic: LayoutStyle) -> Cells {
    let mut t = LayoutTree::new();
    let r = t.new_node(root, false);
    let w = t.new_node(inner, false);
    let cells: Vec<NodeId> = (0..3).map(|_| t.new_node(cell, false)).collect();
    let pics: Vec<NodeId> = cells
        .iter()
        .map(|&c| {
            let p = t.new_node(pic, false);
            t.set_children(c, &[p]);
            p
        })
        .collect();
    let after = t.new_node(boxed(10.0, 10.0), false);
    t.set_children(w, &cells);
    t.set_children(r, &[w, after]);
    run(&mut t, r, (500.0, 900.0));
    Cells {
        t,
        root: r,
        inner: w,
        cells,
        pics,
        after,
    }
}

/// A cell that grows.
fn growing() -> LayoutStyle {
    LayoutStyle {
        grow: 1.0,
        ..Default::default()
    }
}

/// Asserts a row of three 100 dp cells, each holding a 100 by 100 picture, as `c` holds.
fn assert_three_squares(c: &Cells) {
    for (i, (&cell, &p)) in c.cells.iter().zip(&c.pics).enumerate() {
        let x = 100.0 * i as f32;
        assert_eq!(c.t.frame(p), fr(0.0, 0.0, 100.0, 100.0), "picture {i}");
        assert_eq!(c.t.frame(cell), fr(x, 0.0, 100.0, 100.0), "cell {i}");
    }
    assert_eq!(c.t.frame(c.inner), fr(0.0, 0.0, 300.0, 100.0));
    assert_eq!(c.t.frame(c.after), fr(0.0, 100.0, 10.0, 10.0));
}

#[test]
fn a_ratio_child_of_a_growing_cell() {
    // The column stretches the row to 300 dp and the cells grow to 100 dp each: each picture
    // takes its cell's width and is as tall, and so are the cells and the row (CSS agrees).
    let c = cells_of_pictures(boxed(300.0, 800.0), content_row(), growing());
    assert_three_squares(&c);
}

#[test]
fn a_ratio_child_of_a_fixed_cell() {
    let cell = LayoutStyle {
        width: dp(100.0),
        ..Default::default()
    };
    let c = cells_of_pictures(boxed(300.0, 800.0), content_row(), cell);
    assert_three_squares(&c);
}

#[test]
fn a_ratio_child_of_a_fixed_column() {
    let (mut t, r, k) = tree_with(boxed(100.0, 800.0), &[picture(), boxed(10.0, 10.0)]);
    run(&mut t, r, (500.0, 900.0));
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, 100.0, 100.0));
    assert_eq!(t.frame(k[1]), fr(0.0, 100.0, 10.0, 10.0));
}

#[test]
fn a_ratio_child_of_a_growing_column_cell() {
    // The first case turned a quarter: the row stretches the column to 300 dp tall and the
    // cells, rows, grow to 100 dp each. Each picture is stretched to its cell's height and its
    // width follows. The column grows to hold the pictures, so it and the cells are 100 dp
    // wide. CSS differs: it sizes the column from its items before they flex, when the
    // pictures add no width, so the column and the cells are 0 wide and the pictures overflow.
    let cell = LayoutStyle {
        grow: 1.0,
        ..content_row()
    };
    let c = cells_of_pictures(row(800.0, 300.0), LayoutStyle::default(), cell);
    for (i, (&cell, &p)) in c.cells.iter().zip(&c.pics).enumerate() {
        let y = 100.0 * i as f32;
        assert_eq!(c.t.frame(p), fr(0.0, 0.0, 100.0, 100.0), "picture {i}");
        assert_eq!(c.t.frame(cell), fr(0.0, y, 100.0, 100.0), "cell {i}");
    }
    assert_eq!(c.t.frame(c.inner), fr(0.0, 0.0, 100.0, 300.0));
    assert_eq!(c.t.frame(c.after), fr(100.0, 0.0, 10.0, 10.0));
}

#[test]
fn a_ratio_set_later_is_seen() {
    // Whether a box holds a ratio box is kept between passes; a style change below forgets it.
    let plain = LayoutStyle {
        aspect_ratio: None,
        ..picture()
    };
    let mut c = cells_of(boxed(300.0, 800.0), content_row(), growing(), plain);
    assert_eq!(
        c.t.frame(c.inner),
        fr(0.0, 0.0, 300.0, 0.0),
        "no ratio: no height"
    );
    for &p in &c.pics {
        c.t.set_style(p, picture());
    }
    run(&mut c.t, c.root, (500.0, 900.0));
    assert_three_squares(&c);
}

#[test]
fn a_moved_or_removed_ratio_box_is_seen() {
    // Two stretched rows, each holding a growing cell; one picture moves between them. Each
    // row is as tall as the picture while it holds it in the flow, and 0 tall otherwise.
    let mut t = LayoutTree::new();
    let r = t.new_node(boxed(300.0, 800.0), false);
    let (a, b) = (
        t.new_node(content_row(), false),
        t.new_node(content_row(), false),
    );
    let (cell_a, cell_b) = (t.new_node(growing(), false), t.new_node(growing(), false));
    let pic = t.new_node(picture(), false);
    t.set_children(cell_a, &[pic]);
    t.set_children(a, &[cell_a]);
    t.set_children(b, &[cell_b]);
    t.set_children(r, &[a, b]);
    let heights = |t: &mut LayoutTree| {
        run(t, r, (500.0, 900.0));
        (t.frame(a).h, t.frame(b).h)
    };
    assert_eq!(heights(&mut t), (300.0, 0.0), "in the first row");
    t.set_children(cell_b, &[pic]);
    assert_eq!(heights(&mut t), (0.0, 300.0), "moved to the second row");
    let placed = LayoutStyle {
        position: Position::Absolute,
        ..growing()
    };
    t.set_style(cell_b, placed);
    assert_eq!(heights(&mut t), (0.0, 0.0), "its cell out of the flow");
    t.set_style(cell_b, growing());
    assert_eq!(heights(&mut t), (0.0, 300.0), "its cell back in the flow");
    t.remove(pic);
    assert_eq!(heights(&mut t), (0.0, 0.0), "removed");
}

/// A row with no height of its own and a gap of 10, holding `first` and a column with
/// `grow: 4.0` that holds a 100 by 20 box (a line of text), then a box 10 by 10, all in a
/// column 300 wide; with `outer`, that column sits in a root 400 by 800. Returns the tree,
/// the row, its two children and the box after it.
fn row_beside_text(first: LayoutStyle, outer: bool) -> (LayoutTree, NodeId, [NodeId; 2], NodeId) {
    let mut t = LayoutTree::new();
    let column = if outer {
        LayoutStyle {
            width: dp(300.0),
            ..Default::default()
        }
    } else {
        boxed(300.0, 800.0)
    };
    let c = t.new_node(column, false);
    let w = t.new_node(
        LayoutStyle {
            gap: 10.0,
            ..content_row()
        },
        false,
    );
    let a = t.new_node(first, false);
    let text_column = LayoutStyle {
        grow: 4.0,
        ..Default::default()
    };
    let b = t.new_node(text_column, false);
    let line = t.new_node(boxed(100.0, 20.0), false);
    let after = t.new_node(boxed(10.0, 10.0), false);
    t.set_children(b, &[line]);
    t.set_children(w, &[a, b]);
    t.set_children(c, &[w, after]);
    let root = if outer {
        let r = t.new_node(boxed(400.0, 800.0), false);
        t.set_children(r, &[c]);
        r
    } else {
        c
    };
    run(&mut t, root, (500.0, 900.0));
    (t, w, [a, b], after)
}

/// Asserts the row of [`row_beside_text`] with a first child `side` dp square.
fn assert_square_beside_text(t: &LayoutTree, w: NodeId, k: [NodeId; 2], after: NodeId, side: f32) {
    assert_eq!(t.frame(k[0]), fr(0.0, 0.0, side, side), "the square");
    let x = side + 10.0;
    assert_eq!(
        t.frame(k[1]),
        fr(x, 0.0, 300.0 - x, side),
        "the text column"
    );
    assert_eq!(t.frame(w), fr(0.0, 0.0, 300.0, side), "the row");
    assert_eq!(
        t.frame(after),
        fr(0.0, side, 10.0, 10.0),
        "the box after the row"
    );
}

#[test]
fn a_growing_ratio_box_beside_text() {
    // The box's base is 0 and the text column's 100: the box takes a fifth of the 190 dp
    // left, 38, and is as tall. The row is measured 38 tall and laid out so.
    let grown = LayoutStyle {
        grow: 1.0,
        ..ratio(1.0)
    };
    let (t, w, k, after) = row_beside_text(grown, false);
    assert_square_beside_text(&t, w, k, after, 38.0);
}

#[test]
fn a_growing_ratio_box_beside_text_nested() {
    let grown = LayoutStyle {
        grow: 1.0,
        ..ratio(1.0)
    };
    let (t, w, k, after) = row_beside_text(grown, true);
    assert_square_beside_text(&t, w, k, after, 38.0);
}

#[test]
fn a_fixed_box_beside_text() {
    let (t, w, k, after) = row_beside_text(boxed(40.0, 40.0), false);
    assert_square_beside_text(&t, w, k, after, 40.0);
}
