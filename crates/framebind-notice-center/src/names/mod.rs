//! The identifiers of one plugin's notifications.

#[cfg(test)]
mod tests;

/// The most notifications one plugin has names for.
pub const MAX_NOTICE_NAMES: usize = 64;

/// What every prefix starts with: the framework's own names.
const FRAMEWORK: &[u8] = b"dev.framebind.";

const BAD_PREFIX: &str = "a prefix is dev.framebind.<plugin>., with a-z, 0-9 and _ in <plugin>";
const BAD_COUNT: &str = "a plugin has 1 to MAX_NOTICE_NAMES names";

/// The names of one plugin's notifications: its prefix, and a slot from 0 to below their number.
/// The same in every run and version of the app, since a removal reaches what an earlier run left
/// by its name alone.
///
/// The prefix is the plugin's own: two plugins with one prefix would replace and remove each
/// other's notifications. Nothing here can tell two plugins apart, and another prefix no longer
/// reaches what an earlier version left, so each half pins its own in a test. A prefix has one
/// form, `dev.framebind.<plugin>.`, so that no name of one prefix is one of another. A constant of
/// a wrong one does not compile:
///
/// ```
/// use framebind_notice_center::Names;
///
/// const NAMES: Names = Names::new("dev.framebind.example.", 4);
/// ```
///
/// ```compile_fail
/// use framebind_notice_center::Names;
///
/// const NAMES: Names = Names::new("dev.framebind.example", 4);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Names {
    prefix: &'static str,
    count: usize,
}

impl Names {
    /// The `count` names that start with `prefix`.
    ///
    /// # Panics
    ///
    /// When `prefix` is not `dev.framebind.<plugin>.`, with a to z, 0 to 9 and `_` in `<plugin>`,
    /// and when `count` is 0 or above [`MAX_NOTICE_NAMES`]. In a constant neither compiles.
    pub const fn new(prefix: &'static str, count: usize) -> Names {
        assert!(is_prefix(prefix.as_bytes()), "{}", BAD_PREFIX);
        assert!(0 < count && count <= MAX_NOTICE_NAMES, "{}", BAD_COUNT);
        Names { prefix, count }
    }

    pub(crate) fn prefix(&self) -> &'static str {
        self.prefix
    }

    pub(crate) fn count(&self) -> usize {
        self.count
    }

    /// The name of `slot`; `None` when the plugin has no such slot.
    pub(crate) fn name(&self, slot: usize) -> Option<String> {
        (slot < self.count).then(|| format!("{}{slot}", self.prefix))
    }

    /// The slot whose name `is_name` says yes to.
    pub(crate) fn slot(&self, is_name: impl Fn(&str) -> bool) -> Option<usize> {
        (0..self.count).find(|slot| self.name(*slot).is_some_and(|name| is_name(&name)))
    }

    /// The key of a post's run in its notification's `userInfo`.
    pub(crate) fn run_key(&self) -> String {
        format!("{}run", self.prefix)
    }

    /// The key of its number.
    pub(crate) fn number_key(&self) -> String {
        format!("{}post", self.prefix)
    }

    /// The key of the number that comes back with a tap.
    pub(crate) fn place_key(&self) -> String {
        format!("{}place", self.prefix)
    }

    /// The key of the time at which a scheduled one is due, in milliseconds since 1970.
    pub(crate) fn due_key(&self) -> String {
        format!("{}due", self.prefix)
    }

    /// The name of a group of the plugin's notifications, so that none of the app's own has it.
    #[cfg_attr(
        not(any(target_vendor = "apple", test)),
        expect(dead_code, reason = "only a request of the system's holds it")
    )]
    pub(crate) fn thread(&self, thread: &str) -> String {
        format!("{}thread.{thread}", self.prefix)
    }
}

const fn is_prefix(prefix: &[u8]) -> bool {
    let end = FRAMEWORK.len();
    // One character of the plugin's name, and the last dot.
    if prefix.len() < end + 2 || prefix[prefix.len() - 1] != b'.' {
        return false;
    }
    let mut at = 0;
    while at < prefix.len() - 1 {
        let is_right = if at < end {
            prefix[at] == FRAMEWORK[at]
        } else {
            matches!(prefix[at], b'a'..=b'z' | b'0'..=b'9' | b'_')
        };
        if !is_right {
            return false;
        }
        at += 1;
    }
    true
}
