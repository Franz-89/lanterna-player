use super::*;

fn interface(name: &str, address: [u8; 4]) -> Interface {
    Interface {
        name: name.into(),
        up: true,
        loopback: false,
        point_to_point: false,
        address: address.into(),
        prefix: 24,
    }
}

#[test]
fn only_private_addresses_of_usable_interfaces_are_kept_once() {
    let lan = interface("en0", [192, 168, 1, 20]);
    let all = [
        Interface {
            loopback: true,
            ..interface("lo0", [127, 0, 0, 1])
        },
        lan.clone(),
        lan,
        Interface {
            prefix: 16,
            ..interface("en1", [172, 20, 0, 5])
        },
        Interface {
            up: false,
            ..interface("en2", [192, 168, 2, 1])
        },
        Interface {
            point_to_point: true,
            ..interface("utun3", [10, 8, 0, 2])
        },
        interface("en3", [8, 8, 8, 8]),
        interface("en4", [169, 254, 3, 3]),
        interface("en5", [172, 32, 0, 1]),
        interface("docker0", [172, 17, 0, 1]),
    ];
    assert_eq!(
        home_networks(&all, |name| name.starts_with("en")),
        [
            (Ipv4Addr::new(192, 168, 1, 20), 24),
            (Ipv4Addr::new(172, 20, 0, 5), 16)
        ]
    );
    assert!(home_networks(&[], |_| true).is_empty());
}

#[test]
fn this_computer_lists_its_loopback() {
    let all = interfaces();
    let loopback = all
        .iter()
        .find(|i| i.address == Ipv4Addr::LOCALHOST)
        .expect("127.0.0.1 is always there");
    assert!(loopback.up && loopback.loopback);
    assert_eq!(loopback.prefix, 8);
}

#[test]
fn a_mask_may_stop_before_its_zero_bytes() {
    assert_eq!(prefix_of(&[16, 2, 0, 0, 255, 255, 255, 0, 0, 0]), 24);
    assert_eq!(prefix_of(&[7, 0, 0, 0, 255, 255, 255]), 24);
    assert_eq!(prefix_of(&[5, 0, 0, 0, 255]), 8);
    assert_eq!(prefix_of(&[7, 0, 0, 0, 255, 255, 240]), 20);
    assert_eq!(prefix_of(&[0]), 0, "the default route has no mask");
}
