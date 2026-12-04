use super::*;

#[test]
fn stopped_backend_returns_its_final_health_and_closes_the_host() {
    let host = AudioHost::offline(FirewheelConfig::default(), 48_000, 0, 2).unwrap();
    let mount = host.mount("live", MountNeeds::default()).unwrap();
    let generation = host.generation();
    // Simulate a physically stopped backend without opening a CPAL device.
    host.0.runtime.borrow_mut().as_mut().unwrap().close();
    let health = host
        .service_with(|_| panic!("stopped stream advanced its owner"))
        .unwrap();
    assert!(!health.output_ok);
    assert!(!mount.is_current());
    assert_ne!(host.generation(), generation);
    assert!(host.mount_labels().is_empty());
    assert!(host.sample_rate().is_none());
}
