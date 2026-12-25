//! Picture steps in the inbox, and the failed slots the render thread hands back.

use super::*;
use framebind_render::backend::{PictureUpload, SlotSet, TextureSlot};
use std::sync::mpsc;

fn create(slot: u32) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(slot),
        width: 1,
        height: 1,
        opaque: true,
        pixels: vec![7; 4],
    })
}

fn release(slot: u32) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Release {
        slot: TextureSlot::new(slot),
    })
}

fn with_uploads(n: u8, uploads: Vec<TextureUpload>) -> FramePacket {
    FramePacket {
        scene: Scene::default(),
        uploads,
        clear: Rgba(n, 0, 0, 255),
    }
}

/// The picture steps of `uploads`, as `(slot, created)`.
fn picture_steps(uploads: &[TextureUpload]) -> Vec<(u32, bool)> {
    uploads
        .iter()
        .filter_map(|upload| match upload {
            TextureUpload::Picture(PictureUpload::Create { slot, .. }) => {
                Some((slot.index(), true))
            }
            TextureUpload::Picture(PictureUpload::Release { slot }) => Some((slot.index(), false)),
            _ => None,
        })
        .collect()
}

/// A render thread busy with its first draw, so the next packets wait in the inbox.
fn busy() -> (RenderThread, crate::testing::Probe) {
    let (fake, probe) = FakeBackend::new();
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake.gated()), Box::new(log));
    rt.submit(packet(1));
    probe.entered.recv_timeout(WAIT).expect("draw 1 started");
    (rt, probe)
}

/// A create the host has taken, whose picture the cache then released, is cancelled with its
/// release when a newer packet replaces the one it waits in: its pixels leave the inbox then,
/// not when the render thread takes the packet.
#[test]
fn a_released_picture_leaves_no_create_waiting() {
    let (rt, probe) = busy();
    rt.submit(with_uploads(2, vec![region(2), create(3)]));
    assert_eq!(rt.waiting_picture_steps(), [(3, true)], "the create waits");
    rt.submit(with_uploads(3, vec![release(3), region(3)]));
    assert_eq!(
        rt.waiting_picture_steps(),
        [],
        "no create of the slot is left in the inbox, and no release of it"
    );
    probe.go.send(()).expect("release draw 1");
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    let drawn = probe.drawn.recv_timeout(WAIT).expect("draw 3");
    assert_eq!(picture_steps(&drawn.uploads), []);
    assert_eq!(
        drawn.uploads,
        [region(2), region(3)],
        "the glyph steps keep their order"
    );
    rt.stop();
}

/// A release whose create the render thread took already stays: the renderer must free the
/// slot. A slot created again after its release keeps the new create.
#[test]
fn only_a_waiting_create_cancels_its_release() {
    let (rt, probe) = busy();
    rt.submit(with_uploads(2, vec![create(4), create(5)]));
    rt.submit(with_uploads(3, vec![release(4), create(4), release(6)]));
    assert_eq!(
        rt.waiting_picture_steps(),
        [(5, true), (4, true), (6, false)],
        "the first create of 4 and its release go; 4's new create, 5 and 6's release stay"
    );
    probe.go.send(()).expect("release draw 1");
    rt.stop();
}

/// Overlapping pairs cancel each with its own: the place of a create that waits moves down as
/// an earlier cancelled one leaves the list.
#[test]
fn overlapping_pairs_each_cancel_their_own() {
    let (rt, probe) = busy();
    rt.submit(with_uploads(2, vec![create(1), region(2), create(2)]));
    rt.submit(with_uploads(3, vec![release(1), release(2), create(1)]));
    assert_eq!(
        rt.waiting_picture_steps(),
        [(1, true)],
        "only the new create of 1"
    );
    probe.go.send(()).expect("release draw 1");
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    let drawn = probe.drawn.recv_timeout(WAIT).expect("draw 3");
    assert_eq!(
        drawn.uploads.first(),
        Some(&region(2)),
        "the glyph step stays first"
    );
    rt.stop();
}

/// A packet that replaces none merges nothing, and its steps stay as they came, a create and
/// a release of one slot included: the picture plan cancels those itself.
#[test]
fn a_lone_packet_keeps_its_steps() {
    let (rt, probe) = busy();
    rt.submit(with_uploads(2, vec![create(8), release(8)]));
    assert_eq!(rt.waiting_picture_steps(), [(8, true), (8, false)]);
    probe.go.send(()).expect("release draw 1");
    rt.stop();
}

/// The slots a draw failed reach the UI thread, gathered across draws until it takes them,
/// and each once.
#[test]
fn failed_slots_gather_until_taken() {
    let (mut fake, probe) = FakeBackend::new();
    fake.fail_pictures.insert(TextureSlot::new(2));
    fake.fail_pictures.insert(TextureSlot::new(9));
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    rt.submit(with_uploads(1, vec![create(2), create(3)]));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.submit(with_uploads(2, vec![create(9)]));
    probe.drawn.recv_timeout(WAIT).expect("draw 2");
    // The draw sends `Drawn` before it returns its statistics: wait for the thread's next turn.
    rt.submit(packet(3));
    probe.drawn.recv_timeout(WAIT).expect("draw 3");
    let failed: Vec<u32> = rt
        .take_failed_pictures()
        .iter()
        .map(TextureSlot::index)
        .collect();
    assert_eq!(failed, [2, 9]);
    assert!(rt.take_failed_pictures().is_empty(), "taken once");
    rt.stop();
}

/// A draw that failed a slot wakes the host, so the app hears of it even when no frame comes;
/// a draw that failed none does not.
#[test]
fn a_failed_slot_wakes_the_host() {
    let (mut fake, probe) = FakeBackend::new();
    fake.fail_pictures.insert(TextureSlot::new(1));
    let (_, log) = recording_log();
    let rt = RenderThread::spawn(Box::new(fake), Box::new(log));
    let (tx, woke) = mpsc::channel();
    let tx = Mutex::new(tx);
    rt.set_wake(Some(Arc::new(move || {
        let _ = lock(&tx).send(());
    })));
    rt.submit(packet(1));
    probe.drawn.recv_timeout(WAIT).expect("draw 1");
    rt.submit(with_uploads(2, vec![create(1)]));
    woke.recv_timeout(WAIT)
        .expect("the failed slot woke the host");
    assert!(
        woke.try_recv().is_err(),
        "one wake, for the one failing draw"
    );
    let mut expected = SlotSet::new();
    expected.insert(TextureSlot::new(1));
    assert_eq!(rt.take_failed_pictures(), expected);
    rt.stop();
}
