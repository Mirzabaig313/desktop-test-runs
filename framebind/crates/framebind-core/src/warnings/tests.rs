use super::*;

#[test]
fn kinds_merge_and_stay_bounded() {
    let w = Warnings::default();
    w.note("A", 2);
    w.note("B", 1);
    w.note("A", 3);
    assert_eq!(
        w.take(),
        [
            Warning {
                kind: "A",
                count: 5
            },
            Warning {
                kind: "B",
                count: 1
            }
        ]
    );
    assert_eq!(w.take(), [], "drained");
    let kinds: Vec<&'static str> = (0..40)
        .map(|i| &*Box::leak(format!("K{i}").into_boxed_str()))
        .collect();
    for k in &kinds {
        w.note(k, 1);
    }
    let taken = w.take();
    assert_eq!(taken.len(), MAX_KINDS);
    assert_eq!(
        taken.last(),
        Some(&Warning {
            kind: DROPPED,
            count: 9
        })
    );
}
