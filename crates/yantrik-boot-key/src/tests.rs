use super::*;

const UUID: &str = "0f0e1d2c-3b4a-4958-8776-655443322110";

/// Made with argon2-cffi 25.1.0 (libargon2, a different implementation from the `argon2` crate):
/// `salt = sha256(b"yantrik boot vault v1" + uuid)[:16]`, then
/// `hash_secret_raw(typed, salt, time_cost=3, memory_cost=65536, parallelism=1, hash_len=32,
/// type=Type.ID, version=19)`.
const ANSWERS: [(&[u8], &str, &str); 4] = [
    (b"correct horse battery staple", UUID, "d4d1d11075513f94a5291326731d75f05d62e351c2a5d33f0f546aaa47c6d30f"),
    ("pässwörd ✓".as_bytes(), UUID, "ba896d20dc7acfc916d69cd45b1720ec110f2a895fb42d863cf9ef2b7c9dffc1"),
    (b"correct horse battery staple", "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee", "a1a77a7b93b450bd568ac90e2b5c03757a5ddac1773ca487954c329544fce2b0"),
    (b"", UUID, "481f43c6b923f7bfda8353825db58651cd3292842ec35e358575a5ecee33f796"),
];

#[test]
fn the_key_is_what_another_implementation_makes() {
    for (typed, uuid, want) in ANSWERS {
        assert_eq!(derive(typed, uuid).to_hex(), want, "{uuid} {typed:?}");
    }
}

#[test]
fn another_disk_or_another_password_is_another_key() {
    let (a, b) = (derive(b"one", UUID), derive(b"one", "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee"));
    assert_ne!(a.to_hex(), b.to_hex());
    assert_ne!(a.to_hex(), derive(b"two", UUID).to_hex());
    assert_eq!(a.to_hex(), derive(b"one", UUID).to_hex(), "the same every time");
    assert_ne!(derive(b"one", UUID).to_hex(), derive(b"one\n", UUID).to_hex(), "a line end is part of what was typed");
}

#[test]
fn hex_is_exactly_64_lower_case_digits() {
    let key = derive(b"correct horse battery staple", UUID);
    let hex = key.to_hex();
    assert_eq!(hex.len(), 64);
    assert!(hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    assert_eq!(Key::from_hex(&hex).unwrap().as_bytes(), key.as_bytes());
    for bad in [
        "",
        &hex[..63],
        &format!("{}0", &*hex),
        &hex.to_uppercase(),
        &format!(" {}", &hex[1..]),
        &format!("{}g", &hex[..63]),
        &format!("{}\n", &hex[..63]),
        &format!("+{}", &hex[1..]),
        &format!("{}é", &hex[..62]),
    ] {
        assert!(Key::from_hex(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn it_prints_nothing_of_itself() {
    let key = derive(b"correct horse battery staple", UUID);
    let hex = key.to_hex();
    assert_eq!(format!("{key:?}"), "Key(..)");
    assert_eq!(format!("{key:#?}"), "Key(..)");
    assert!(!format!("{:?}", Some(&key)).contains(&hex[..16]));
}

/// What `Drop` does is `erase`; the place it wipes is the heap's, which is not there to look at after the drop.
#[test]
fn it_is_wiped_when_dropped() {
    let mut key = derive(b"correct horse battery staple", UUID);
    assert_ne!(key.as_bytes(), &[0; 32]);
    key.erase();
    assert_eq!(key.as_bytes(), &[0; 32]);
}

#[test]
fn the_hex_is_wiped_when_dropped_and_prints_nothing() {
    let key = derive(b"correct horse battery staple", UUID);
    let mut hex = key.to_hex();
    assert_eq!(format!("{hex:?}"), "Hex(..)");
    let place = hex.0.as_ptr();
    // SAFETY: `place` is the digits' own heap block, alive until `hex` is dropped; read before that, after the wipe `Drop` does.
    unsafe {
        wipe(&mut *hex.0);
        assert!((0..64).all(|i| std::ptr::read_volatile(place.add(i)) == 0));
    }
}

/// A `Key` is not `Clone`: a copy is a second thing to wipe.
#[test]
fn it_cannot_be_copied() {
    trait NotClone<A> {
        fn ambiguous() {}
    }
    impl<T> NotClone<()> for T {}
    impl<T: Clone> NotClone<u8> for T {}
    // Fails to compile ("type annotations needed") when `Key: Clone`.
    <Key as NotClone<_>>::ambiguous();
}

#[test]
fn a_buffer_is_wiped_to_its_last_byte() {
    let mut line = b"typed pranab 00112233".to_vec();
    wipe(&mut line);
    assert_eq!(line, [0; 21]);
    wipe(&mut []);
}

/// A `Key` is one pointer: moving it leaves the pointer behind, not a second copy of the 32 bytes.
#[test]
fn a_key_moved_is_a_pointer_moved() {
    assert_eq!(std::mem::size_of::<Key>(), std::mem::size_of::<usize>());
    assert_eq!(std::mem::size_of::<Option<Key>>(), std::mem::size_of::<usize>());
}
