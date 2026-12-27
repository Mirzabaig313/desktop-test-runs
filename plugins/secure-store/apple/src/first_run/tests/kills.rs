//! The process is killed, or the power goes, in place of each step in turn. Then a new process
//! runs.

use framebind_plugin_secure_store::Secret;
use framebind_plugin_secure_store::platform::{SecretKeeper, Strength};

use crate::tests::fake::{Device, Item, Process, SERVICE};

const ANY: Strength = Strength::any_strength();
const OLD: &str = "an-old-installs";
const NEW: &str = "this-installs";

/// The rule's nine steps, the look for the marker before the put, and the put's two.
const STEPS: usize = 12;

fn secret() -> Secret {
    Secret::new(b"new".to_vec().into())
}

/// A put in a new process that ends in place of `step`: whether the put said that it stored.
fn put_until(device: &Device, step: usize) -> bool {
    let keeper = Process::on_an_iphone(device).keeper();
    let put = device.until_killed(step, || keeper.put(NEW, &secret(), ANY));
    put.is_some_and(|put| {
        put.expect("nothing fails here");
        true
    })
}

/// What a new process finds: never a secret of the old install, and the new one's when `is_stored`.
fn check_the_next_start(device: &Device, is_stored: bool, how: &str) {
    let keeper = Process::on_an_iphone(device).keeper();
    let old = keeper.get(OLD, ANY).expect("a get");
    assert!(old.is_none(), "{how}: an old install's secret is read");
    let new = keeper.get(NEW, ANY).expect("a get");
    assert!(
        !is_stored || new.is_some(),
        "{how}: a new secret was erased"
    );
    keeper.put(NEW, &secret(), ANY).expect("a put");
    let again = Process::on_an_iphone(device).keeper();
    let found = again.get(NEW, ANY).expect("a get");
    assert!(found.is_some(), "{how}: the start after that erased it");
}

fn end_at_each_step(cuts_the_power: bool) {
    // One more than there are: that put ends well.
    for step in 0..=STEPS {
        let device = Device::new().holding(&[Item::of(SERVICE, OLD, b"x")]);
        let is_stored = put_until(&device, step);
        assert_eq!(is_stored, step == STEPS, "{step}");
        if cuts_the_power {
            device.cut_the_power();
        }
        check_the_next_start(&device, is_stored, &format!("ended at step {step}"));
    }
}

#[test]
fn a_kill_at_each_step_ends_well() {
    end_at_each_step(false);
}

#[test]
fn a_power_cut_at_each_step_ends_well() {
    end_at_each_step(true);
}

/// A second end in the start after the first one.
#[test]
fn two_kills_end_well() {
    for first in 0..STEPS {
        for second in 0..=STEPS {
            for cuts_the_power in [false, true] {
                let device = Device::new().holding(&[Item::of(SERVICE, OLD, b"x")]);
                put_until(&device, first);
                if cuts_the_power {
                    device.cut_the_power();
                }
                let is_stored = put_until(&device, second);
                if cuts_the_power {
                    device.cut_the_power();
                }
                let how = format!("ended at {first}, then at {second}");
                check_the_next_start(&device, is_stored, &how);
            }
        }
    }
}

/// An install that has run before loses nothing, wherever a later run ends.
#[test]
fn a_kill_in_a_later_run_erases_nothing() {
    for cuts_the_power in [false, true] {
        for step in 0..=6 {
            let device = Device::new();
            let first = Process::on_an_iphone(&device).keeper();
            first.put("kept", &secret(), ANY).expect("a put");
            put_until(&device, step);
            if cuts_the_power {
                device.cut_the_power();
            }
            let next = Process::on_an_iphone(&device).keeper();
            let kept = next.get("kept", ANY).expect("a get");
            assert!(kept.is_some(), "a kill at step {step} erased it");
        }
    }
}
