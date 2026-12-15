//! The move to the background with TalkBack's adapter: the adapter is replaced and
//! accessibility stays on.

use super::*;
use framebind_core::testing::AppCounts;
use framebind_core::{Rgba, Urgency, Visual, announce};

const SHOWN: Rgba = Rgba(250, 250, 250, 255);
const AWAY: Rgba = Rgba(20, 20, 20, 255);

/// An app with a line of text on a background that follows `Env::foreground` (`SHOWN`, or
/// `AWAY` once it left the screen), so the move to the background draws a frame.
fn vault() -> AppConfig {
    AppConfig::new(move || {
        move |cx: &mut BuildCx| -> ElementId {
            let foreground = cx.env().foreground;
            let root = cx.element();
            cx.bind_visual(root, move || {
                let background = if foreground.get() { SHOWN } else { AWAY };
                Visual::default().background(background)
            });
            let text = framebind_widgets::text(|| "Account number 1234".to_owned()).build(cx);
            cx.set_children(root, &[text]);
            root
        }
    })
}

/// A host of [`vault`] on a fake that keeps its scenes as Vulkan does, after its first frame.
fn vault_host() -> (Host, Probe) {
    let (mut host, _) = host_with(vault());
    assert!(host.config(DENSITY, 1.0, 0, false));
    let (mut fake, probe) = FakeBackend::new();
    fake.recycles = true;
    host.attach(Box::new(fake), SIZE);
    let (_, d) = draw(&mut host, &probe, 0);
    assert!(d.glyphs > 0, "the text shows");
    (host, probe)
}

/// The move to the background, and its masked frame (on `AWAY`).
fn leave(host: &mut Host, probe: &Probe) {
    host.foreground(false);
    let masked = probe.drawn.recv_timeout(WAIT).expect("the masked frame");
    assert_eq!(masked.clear, AWAY);
}

/// The adapter, with its copy of what was shown, goes for a fresh one, which takes no tree
/// until a service asks for a node. Accessibility stays on: an announcement after the return
/// is kept. (That the masked tree's events still wait for the flush after `nativeForeground`
/// is `background_hands_the_masked_tree_over_at_once`.)
#[test]
fn background_replaces_the_adapter_and_keeps_accessibility() {
    let (mut host, probe) = vault_host();
    start_a11y(&mut host);
    leave(&mut host, &probe);
    let built = host.a11y.trees_built();
    host.foreground(true);
    draw(&mut host, &probe, 1);
    assert_eq!(
        host.a11y.trees_built(),
        built,
        "a fresh adapter takes no change"
    );
    host.core.app.update(|| announce("Back", Urgency::Polite));
    assert_eq!(
        AppCounts::of(&host.core.app).pending_announcements,
        1,
        "still active"
    );
}
