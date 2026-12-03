use light_client::freshness_floor;

#[test]
fn no_time_passed_allows_the_lag() {
    assert_eq!(freshness_floor(1000, 0, 300), 975);
}

#[test]
fn the_floor_moves_with_the_device_clock() {
    // an hour after verifying slot 1000, the chain is past slot 1300; 5 minutes of lag allowed
    assert_eq!(freshness_floor(1000, 3600, 300), 1275);
    assert!(1000 < freshness_floor(1000, 3600, 300));
}

#[test]
fn saturates_instead_of_wrapping() {
    assert_eq!(freshness_floor(3, 0, 300), 0);
    assert_eq!(freshness_floor(u64::MAX, 3600, 0), u64::MAX);
}
