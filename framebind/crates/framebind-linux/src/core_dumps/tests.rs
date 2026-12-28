use super::*;

fn filter() -> String {
    std::fs::read_to_string(FILTER_PATH).expect("the kernel says its mask")
}

/// One test, because the settings belong to the process.
#[test]
fn a_dump_holds_nothing_unless_allowed() {
    let (limit, mask) = (getrlimit(Resource::Core), filter());
    let refused = std::cell::Cell::new(0);
    turn_off(&|_| refused.set(refused.get() + 1));
    assert_eq!(refused.get(), 0, "no line");
    assert_eq!(getrlimit(Resource::Core).current, Some(0));
    assert_eq!(filter().trim(), "00000000");
    turn_off(&|_| {});
    allow();
    assert_eq!(
        getrlimit(Resource::Core).current,
        limit.current,
        "what the system had, after a second call too"
    );
    assert_eq!(filter(), mask);
}
