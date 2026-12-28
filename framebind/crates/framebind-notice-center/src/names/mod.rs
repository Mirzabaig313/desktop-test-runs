#[cfg(test)]
mod tests;

/// The most notifications a plugin can name.
pub const MAX_NOTICE_NAMES: usize = 64;

const FRAMEWORK: &[u8] = b"dev.framebind.";

const BAD_PREFIX: &str = "a prefix is dev.framebind.<plugin>., with a-z, 0-9 and _ in <plugin>";
const BAD_COUNT: &str = "a plugin has 1 to MAX_NOTICE_NAMES names";

/// The names of one plugin's notifications: a prefix, and a slot from 0 to below `count`. Keep them
/// the same in every version of the app, since a removal finds what an earlier run left by its name
/// alone.
///
/// The prefix has to be the plugin's own, or two plugins would replace and remove each other's
/// notifications. Nothing here can check that. It always has the form `dev.framebind.<plugin>.`, so
/// no name of one prefix is also a name of another. In a constant, a wrong prefix does not compile:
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
    /// If `prefix` is not `dev.framebind.<plugin>.` with a to z, 0 to 9 and `_` in `<plugin>`, or
    /// if `count` is 0 or above [`MAX_NOTICE_NAMES`]. In a constant this is a compile error.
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

    pub(crate) fn name(&self, slot: usize) -> Option<String> {
        (slot < self.count).then(|| format!("{}{slot}", self.prefix))
    }

    pub(crate) fn slot(&self, is_name: impl Fn(&str) -> bool) -> Option<usize> {
        (0..self.count).find(|slot| self.name(*slot).is_some_and(|name| is_name(&name)))
    }

    pub(crate) fn run_key(&self) -> String {
        format!("{}run", self.prefix)
    }

    pub(crate) fn number_key(&self) -> String {
        format!("{}post", self.prefix)
    }

    pub(crate) fn place_key(&self) -> String {
        format!("{}place", self.prefix)
    }

    /// The `userInfo` key of a scheduled notification's due time, in milliseconds since 1970.
    pub(crate) fn due_key(&self) -> String {
        format!("{}due", self.prefix)
    }

    /// Prefixes a group name, so that it never equals one of the app's own.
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
    // At least one character of the plugin's name, and the last dot.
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
