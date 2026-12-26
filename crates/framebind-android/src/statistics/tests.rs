use super::*;

#[test]
fn the_vulkan_line_adds_gpu_when_given() {
    assert_eq!(vulkan_log_line((1, 3), None), "vulkan=1.3");
    let mali = GpuFacts {
        name: "Mali-G720_MC8",
        driver: 0x0100_0042,
        depth: true,
        occlusion_precise: true,
    };
    assert_eq!(
        vulkan_log_line((1, 4), Some(mali)),
        "vulkan=1.4 gpu=Mali-G720_MC8 driver=0x1000042 depth=1 occlusion_precise=1"
    );
    let bare = GpuFacts {
        name: "",
        driver: 0,
        depth: false,
        occlusion_precise: false,
    };
    assert_eq!(
        vulkan_log_line((1, 1), Some(bare)),
        "vulkan=1.1 gpu= driver=0x0 depth=0 occlusion_precise=0"
    );
}

#[test]
fn the_two_facts_print_apart() {
    // `depth` and `occlusion_precise` are independent: each key follows its own fact.
    let facts = |depth, occlusion_precise| GpuFacts {
        name: "g",
        driver: 1,
        depth,
        occlusion_precise,
    };
    assert_eq!(
        vulkan_log_line((1, 3), Some(facts(true, false))),
        "vulkan=1.3 gpu=g driver=0x1 depth=1 occlusion_precise=0"
    );
    assert_eq!(
        vulkan_log_line((1, 3), Some(facts(false, true))),
        "vulkan=1.3 gpu=g driver=0x1 depth=0 occlusion_precise=1"
    );
}
