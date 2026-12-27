//! The checks that every platform half runs, over the fake Windows and a real folder.

use framebind_plugin_secure_store::platform::testing::{FakeSystem, Planted, check_half};

use super::*;

/// On Windows the half that an app registers; elsewhere that half has another store, so the engine
/// alone, which is a half too.
#[cfg(windows)]
type Half = crate::SecureStoreHalf;
#[cfg(not(windows))]
type Half = SecureStoreEngine<BlobKeeper>;

impl FakeSystem for FakeWindows {
    type Half = Half;

    fn new() -> FakeWindows {
        FakeWindows::new()
    }

    fn bench(&self) -> &Bench {
        &self.bench
    }

    fn half(&self) -> Half {
        let engine = self.bench.engine(self.keeper(APP));
        #[cfg(windows)]
        let engine = crate::SecureStoreHalf::with_engine(Some((engine, Box::new(|| {}))));
        engine
    }

    fn plant(&self, name: &str, secret: &[u8], planted: Planted) -> bool {
        let path = file(&self.base, name);
        let bytes = match planted {
            Planted::InHardware => return false,
            Planted::OfAnUnknownVersion => vec![2, 0],
            Planted::Damaged => vec![1, 1, 4, 0, 0, 0, 7],
            _ => {
                put(&self.keeper(APP), name, secret).expect("a put");
                let is_lost = planted == Planted::WithoutItsKey;
                self.fail_opening(is_lost.then_some(codes::BAD_KEY_STATE));
                return true;
            }
        };
        fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        fs::write(path, bytes).expect("written");
        true
    }

    fn holds(&self, name: &str) -> bool {
        file(&self.base, name).exists()
    }
}

#[test]
fn the_files_pass_the_shared_checks() {
    check_half::<FakeWindows>();
}
