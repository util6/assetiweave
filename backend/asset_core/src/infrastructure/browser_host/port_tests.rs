use super::*;

#[test]
fn concurrent_leases_never_share_a_port() {
    let allocator = CdpPortAllocator::new();

    let leases: Vec<CdpPortLease> = (0..8)
        .map(|_| allocator.allocate().expect("端口分配应成功"))
        .collect();
    let ports: std::collections::HashSet<u16> = leases.iter().map(CdpPortLease::port).collect();

    assert_eq!(ports.len(), leases.len(), "同时存活的租约不得复用端口");
    assert_eq!(allocator.active_count(), leases.len());
}

#[test]
fn endpoint_targets_loopback_with_allocated_port() {
    let allocator = CdpPortAllocator::new();
    let lease = allocator.allocate().expect("端口分配应成功");

    assert_eq!(
        lease.endpoint(),
        format!("http://127.0.0.1:{}", lease.port())
    );
}

#[test]
fn lease_drop_releases_the_registry_slot() {
    let allocator = CdpPortAllocator::new();
    {
        let _held = allocator.allocate().expect("端口分配应成功");
        assert_eq!(allocator.active_count(), 1);
    }

    assert_eq!(allocator.active_count(), 0);
    assert!(allocator.allocate().is_ok(), "释放后应可继续分配");
}
