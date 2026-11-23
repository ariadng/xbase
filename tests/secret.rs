// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Tests of `ct::eq`, `Secret` and `Wipe`: catalogue 7.2 of the proposal
//! (S1 to S14).

mod common;

use std::fmt;
use std::marker::PhantomData;

use common::Rng;
use xbase::log::{ToValue, Value};
use xbase::{Secret, Wipe, ct};

#[test]
fn two_empty_slices_are_equal() {
    // S1
    assert!(ct::eq(b"", b""));
    assert!(ct::eq(&[], &Vec::new()));
}

#[test]
fn different_lengths_are_not_equal() {
    // S2
    assert!(!ct::eq(b"a", b""));
    assert!(!ct::eq(b"", b"a"));
    assert!(!ct::eq(&[7u8; 31], &[7u8; 32]));
    assert!(!ct::eq(&[7u8; 32], &[7u8; 31]));
    // A common prefix, or zeros, do not make them equal.
    assert!(!ct::eq(b"token", b"token\0"));
    assert!(!ct::eq(&[0u8; 0], &[0u8; 1]));
}

#[test]
fn equal_slices_are_equal() {
    // S3
    let mut rng = Rng::new(3);
    for len in [1usize, 16, 32, 1_000_000] {
        let a = rng.bytes(len);
        let b = a.clone();
        assert!(ct::eq(&a, &b), "length {len}");
        assert!(ct::eq(&a, &a), "length {len}");
    }
    assert!(ct::eq(&[0u8; 64], &[0u8; 64]));
    assert!(ct::eq(&[0xFFu8; 64], &[0xFFu8; 64]));
}

#[test]
fn one_different_bit_is_found() {
    // S4
    let mut rng = Rng::new(4);
    for len in [1usize, 2, 16, 32, 33, 1_000] {
        let a = rng.bytes(len);

        let mut first = a.clone();
        first[0] ^= 0x80;
        assert!(!ct::eq(&a, &first), "first byte, length {len}");

        let mut last = a.clone();
        last[len - 1] ^= 0x01;
        assert!(!ct::eq(&a, &last), "last byte, length {len}");

        for _ in 0..50 {
            let mut other = a.clone();
            let index = rng.range(0, len - 1);
            other[index] ^= 1 << rng.below(8);
            assert!(!ct::eq(&a, &other), "byte {index}, length {len}");
            assert!(!ct::eq(&other, &a), "byte {index}, length {len}");
        }
    }
    // A million bytes that differ only in the very last bit.
    let a = vec![0xA5u8; 1_000_000];
    let mut b = a.clone();
    b[999_999] ^= 1;
    assert!(!ct::eq(&a, &b));
}

#[test]
fn ct_eq_agrees_with_plain_equality() {
    // S4 (property 11 of proposal 8.4)
    let mut rng = Rng::new(common::DEFAULT_SEED);
    for case in 0..common::DEFAULT_CASES {
        let a = rng.byte_string();
        let b = match rng.below(4) {
            0 => a.clone(),
            1 => common::mutate::flip_bit(&mut rng, &a),
            2 => common::mutate::any(&mut rng, &a),
            _ => rng.byte_string(),
        };
        assert_eq!(ct::eq(&a, &b), a == b, "case {case}");
        assert_eq!(ct::eq(&b, &a), a == b, "case {case}");
    }
}

#[test]
fn debug_is_always_the_fixed_text() {
    // S5
    const FIXED: &str = "Secret([redacted])";
    let bytes = Secret::new(b"hunter2-bytes".to_vec());
    let text = Secret::new(String::from("hunter2-text"));
    let array = Secret::new([0x42u8; 32]);
    let number = Secret::new(0xDEAD_BEEF_u64);
    let boxed = Secret::new(vec![1u8, 2, 3].into_boxed_slice());
    assert_eq!(format!("{bytes:?}"), FIXED);
    assert_eq!(format!("{bytes:#?}"), FIXED);
    assert_eq!(format!("{text:?}"), FIXED);
    assert_eq!(format!("{text:#?}"), FIXED);
    assert_eq!(format!("{array:?}"), FIXED);
    assert_eq!(format!("{array:#?}"), FIXED);
    assert_eq!(format!("{number:?}"), FIXED);
    assert_eq!(format!("{boxed:?}"), FIXED);
    // Width, fill and other flags change nothing.
    assert_eq!(format!("{text:>40?}"), FIXED);
    assert_eq!(format!("{text:040?}"), FIXED);
    assert_eq!(format!("{array:x?}"), FIXED);
    // An empty secret looks the same as a full one.
    assert_eq!(format!("{:?}", Secret::new(String::new())), FIXED);
}

#[test]
fn a_struct_that_holds_a_secret_does_not_show_it() {
    // S6
    #[derive(Debug)]
    #[allow(dead_code)]
    struct Login {
        user: String,
        password: Secret<String>,
        key: Secret<Vec<u8>>,
        pin: Option<Secret<[u8; 4]>>,
    }
    let login = Login {
        user: String::from("alice"),
        password: Secret::new(String::from("hunter2")),
        key: Secret::new(vec![0x68, 0x75, 0x6E]),
        pin: Some(Secret::new([1, 2, 3, 4])),
    };
    for shown in [format!("{login:?}"), format!("{login:#?}")] {
        assert!(shown.contains("alice"), "{shown}");
        assert_eq!(shown.matches("Secret([redacted])").count(), 3, "{shown}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(!shown.contains("104"), "{shown}");
        assert!(!shown.contains("0x68"), "{shown}");
        assert!(!shown.contains("1, 2"), "{shown}");
    }
}

#[test]
fn wiping_a_vector_zeroes_its_whole_buffer() {
    // S7
    let mut bytes: Vec<u8> = Vec::with_capacity(64);
    bytes.extend_from_slice(&[0xAA, 0xBB, 0xCC]);
    let pointer = bytes.as_ptr();
    let capacity = bytes.capacity();
    assert!(capacity >= 64);

    bytes.wipe();

    assert!(bytes.is_empty());
    // The same buffer: it was neither freed nor moved.
    assert_eq!(bytes.as_ptr(), pointer);
    assert_eq!(bytes.capacity(), capacity);
    // Read the whole buffer back. (`resize` writes zeros itself, so this
    // step alone proves little. The unit test of `zero_whole_buffer` in
    // src/secret.rs reads the buffer before anything is written again,
    // and `a_wiped_buffer_holds_zeros_as_the_operating_system_sees_it`
    // below reads it from outside.)
    bytes.resize(capacity, 0);
    assert_eq!(bytes.as_ptr(), pointer);
    assert!(bytes.iter().all(|&byte| byte == 0));

    // A vector that is full to its capacity.
    let mut full = vec![0xFFu8; 4_096];
    let pointer = full.as_ptr();
    full.wipe();
    assert!(full.is_empty());
    assert_eq!(full.as_ptr(), pointer);

    // Wiping twice is fine.
    full.wipe();
    assert!(full.is_empty());
}

#[test]
fn wiping_a_string_zeroes_its_whole_buffer() {
    // S8
    let mut text = String::with_capacity(64);
    text.push_str("hunter2 \u{1f512}");
    let pointer = text.as_ptr();
    let capacity = text.capacity();

    text.wipe();

    assert_eq!(text, "");
    assert!(text.is_empty());
    assert_eq!(text.as_ptr(), pointer);
    assert_eq!(text.capacity(), capacity);
    let mut bytes = text.into_bytes();
    bytes.resize(capacity, 0);
    assert_eq!(bytes.as_ptr(), pointer);
    assert!(bytes.iter().all(|&byte| byte == 0));
}

#[test]
fn wiping_something_empty_does_nothing() {
    // S9
    let mut bytes: Vec<u8> = Vec::new();
    bytes.wipe();
    assert!(bytes.is_empty());
    assert_eq!(bytes.capacity(), 0);

    let mut text = String::new();
    text.wipe();
    assert!(text.is_empty());
    assert_eq!(text.capacity(), 0);

    let mut boxed: Box<[u8]> = Box::new([]);
    boxed.wipe();
    assert!(boxed.is_empty());

    let mut nothing: [u8; 0] = [];
    nothing.wipe();

    // And dropping empty secrets is fine too.
    drop(Secret::new(Vec::<u8>::new()));
    drop(Secret::new(String::new()));
}

#[test]
fn wiping_arrays_and_integers_gives_zero() {
    // S10
    let mut array = [0xFFu8; 32];
    array.wipe();
    assert_eq!(array, [0u8; 32]);

    let mut one = [7u8; 1];
    one.wipe();
    assert_eq!(one, [0]);

    let mut large = [0x5Au8; 4_096];
    large.wipe();
    assert!(large.iter().all(|&byte| byte == 0));

    let mut boxed: Box<[u8]> = vec![9u8; 100].into_boxed_slice();
    let pointer = boxed.as_ptr();
    boxed.wipe();
    assert_eq!(boxed.len(), 100);
    assert_eq!(boxed.as_ptr(), pointer);
    assert!(boxed.iter().all(|&byte| byte == 0));

    let mut a = u8::MAX;
    let mut b = u16::MAX;
    let mut c = u32::MAX;
    let mut d = u64::MAX;
    let mut e = u128::MAX;
    a.wipe();
    b.wipe();
    c.wipe();
    d.wipe();
    e.wipe();
    assert_eq!((a, b, c, d, e), (0, 0, 0, 0, 0));
}

#[test]
fn a_clone_is_an_independent_secret() {
    // S11
    let first = Secret::new(b"the key bytes".to_vec());
    let mut second = first.clone();
    assert!(first.eq_ct(&second));
    assert_ne!(first.expose().as_ptr(), second.expose().as_ptr());

    // Changing one does not change the other.
    second.expose_mut()[0] = b'T';
    assert_eq!(first.expose(), b"the key bytes");
    assert_eq!(second.expose(), b"The key bytes");

    // Dropping one (which wipes it) leaves the other whole.
    drop(first);
    assert_eq!(second.expose(), b"The key bytes");
    let third = second.clone();
    drop(second);
    assert_eq!(third.expose(), b"The key bytes");

    let text = Secret::new(String::from("pass"));
    let copy = text.clone();
    drop(text);
    assert_eq!(copy.expose(), "pass");

    // Each clone is wiped when it is dropped, each exactly once, and a
    // clone that still lives was not. (The edge-case audit found that
    // this test passed when `Drop` did not wipe at all.)
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[derive(Clone)]
    struct Counted {
        wipes: Arc<AtomicUsize>,
        value: u32,
    }
    impl Wipe for Counted {
        fn wipe(&mut self) {
            self.wipes.fetch_add(1, Ordering::SeqCst);
            self.value = 0;
        }
    }
    let wipes = Arc::new(AtomicUsize::new(0));
    let first = Secret::new(Counted {
        wipes: Arc::clone(&wipes),
        value: 7,
    });
    let second = first.clone();
    let third = second.clone();
    assert_eq!(wipes.load(Ordering::SeqCst), 0);
    drop(first);
    assert_eq!(wipes.load(Ordering::SeqCst), 1);
    assert_eq!(second.expose().value, 7);
    assert_eq!(third.expose().value, 7);
    drop(third);
    assert_eq!(wipes.load(Ordering::SeqCst), 2);
    assert_eq!(second.expose().value, 7);
    drop(second);
    assert_eq!(wipes.load(Ordering::SeqCst), 3);
}

/// The bytes of this program's own memory from `pointer` on, read
/// through the operating system, or `None` where that cannot be done.
///
/// This is how a test in safe Rust can look at a buffer past its
/// length: a vector that was wiped has the length 0, and safe Rust
/// gives no way to read the room behind the length. Linux shows the
/// memory of a program as the file `/proc/self/mem`; reading a part of
/// that file that the program owns is an ordinary, safe file read.
#[cfg(target_os = "linux")]
fn memory_at(pointer: *const u8, len: usize) -> Option<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut memory = std::fs::File::open("/proc/self/mem").ok()?;
    memory.seek(SeekFrom::Start(pointer as usize as u64)).ok()?;
    let mut bytes = vec![0u8; len];
    memory.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(target_os = "linux")]
#[test]
fn a_wiped_buffer_holds_zeros_as_the_operating_system_sees_it() {
    // S15 (a new item; see docs/plan/catalogue-additions.md), S7, S8.
    // The edge-case audit found that S8 passed, and the whole suite
    // with it, when `String::wipe` only cleared the string: the old
    // test read the buffer back through `resize`, which writes the
    // zeros itself. Here the buffer is read while the test still owns
    // it and before anything is written to it again.
    //
    // What this can show: after `wipe` returned, every byte of the
    // buffer the value owns, the full capacity, is zero in memory.
    // What it cannot show: that no copy was made before (a move, a
    // vector that grew), and that the same holds for a buffer that is
    // freed right after the wipe, where the compiler could in theory
    // drop the stores.

    // First: the way of reading sees what it should. A vector that is
    // only cleared still holds its bytes behind its length.
    let mut control = vec![0xC7u8; 64];
    control.clear();
    let Some(seen) = memory_at(control.as_ptr(), control.capacity()) else {
        eprintln!("cannot read /proc/self/mem here: the wipe was not looked at from outside");
        return;
    };
    assert!(
        seen.iter().take(64).all(|&byte| byte == 0xC7),
        "reading the memory of this program does not show what is in it"
    );
    drop(control);

    // A string with room to spare: the text, and old text in the room
    // behind it.
    let mut text = String::with_capacity(96);
    text.push_str("hunter2 hunter2 hunter2 hunter2 hunter2 hunter2");
    text.truncate(7);
    let pointer = text.as_ptr();
    let capacity = text.capacity();
    let before = memory_at(pointer, capacity).unwrap();
    assert_eq!(&before[..15], b"hunter2 hunter2");
    text.wipe();
    assert_eq!(text, "");
    assert_eq!(text.as_ptr(), pointer);
    assert_eq!(text.capacity(), capacity);
    let after = memory_at(pointer, capacity).unwrap();
    assert!(after.iter().all(|&byte| byte == 0), "{after:?}");
    drop(text);

    // The same for a vector: three bytes in use, sixty-one old ones in
    // the room behind them.
    let mut bytes = vec![0xAAu8; 64];
    bytes.truncate(3);
    let pointer = bytes.as_ptr();
    let capacity = bytes.capacity();
    let before = memory_at(pointer, capacity).unwrap();
    assert!(before.iter().take(64).all(|&byte| byte == 0xAA));
    bytes.wipe();
    assert!(bytes.is_empty());
    assert_eq!(bytes.as_ptr(), pointer);
    let after = memory_at(pointer, capacity).unwrap();
    assert!(after.iter().all(|&byte| byte == 0), "{after:?}");
    drop(bytes);

    // A boxed slice and an array, which can also be read directly.
    let mut boxed: Box<[u8]> = vec![0x5Au8; 48].into_boxed_slice();
    boxed.wipe();
    assert!(
        memory_at(boxed.as_ptr(), 48)
            .unwrap()
            .iter()
            .all(|&b| b == 0)
    );
    assert!(boxed.iter().all(|&byte| byte == 0));
    let mut array = [0x5Au8; 48];
    array.wipe();
    assert!(
        memory_at(array.as_ptr(), 48)
            .unwrap()
            .iter()
            .all(|&b| b == 0)
    );

    // A secret that is still alive was not wiped by a look at it.
    let secret = Secret::new(String::from("still here"));
    let seen = memory_at(secret.expose().as_ptr(), 10).unwrap();
    assert_eq!(seen, b"still here");
}

#[test]
fn secrets_compare_in_constant_time() {
    // S12
    let a = Secret::new(String::from("token-one"));
    assert!(a.eq_ct(&Secret::new(String::from("token-one"))));
    assert!(a.eq_ct(&a));
    assert!(!a.eq_ct(&Secret::new(String::from("token-two"))));
    assert!(!a.eq_ct(&Secret::new(String::from("token-on"))));
    assert!(!a.eq_ct(&Secret::new(String::from("token-one "))));
    assert!(!a.eq_ct(&Secret::new(String::new())));

    let key = Secret::new([7u8; 32]);
    let mut other = [7u8; 32];
    assert!(key.eq_ct(&Secret::new(other)));
    other[31] = 8;
    assert!(!key.eq_ct(&Secret::new(other)));

    let bytes = Secret::new(vec![1u8, 2, 3]);
    assert!(bytes.eq_ct(&Secret::from(vec![1u8, 2, 3])));
    assert!(!bytes.eq_ct(&Secret::from(vec![1u8, 2])));
    assert!(Secret::new(Vec::<u8>::new()).eq_ct(&Secret::new(Vec::new())));
}

#[test]
fn a_secret_as_a_log_value_is_redacted() {
    // S13
    // The type decides it, whatever is inside. The sinks then write
    // `[redacted]` for this value under any key (their tests: G26).
    assert!(matches!(
        Secret::new(String::from("hunter2")).to_value(),
        Value::Redacted
    ));
    assert!(matches!(
        Secret::new(vec![1u8, 2]).to_value(),
        Value::Redacted
    ));
    assert!(matches!(Secret::new([0u8; 16]).to_value(), Value::Redacted));
    assert!(matches!(Secret::new(7u64).to_value(), Value::Redacted));
    assert!(matches!(
        Secret::new(String::new()).to_value(),
        Value::Redacted
    ));
    // Also behind a reference and inside an `Option`, as the macros see it.
    let secret = Secret::new(String::from("hunter2"));
    let by_ref: &Secret<String> = &secret;
    let by_ref_ref: &&Secret<String> = &by_ref;
    assert!(matches!(ToValue::to_value(&by_ref), Value::Redacted));
    assert!(matches!(ToValue::to_value(&by_ref_ref), Value::Redacted));
    assert!(matches!(Some(&secret).to_value(), Value::Redacted));
}

/// Tells at run time whether a type has a trait, without needing it to.
/// The method on the struct is picked when the bound holds; the method
/// of the trait is the fallback.
struct Probe<T>(PhantomData<T>);

trait Fallback {
    fn has_display(&self) -> bool {
        false
    }
    fn has_eq(&self) -> bool {
        false
    }
    fn has_hash(&self) -> bool {
        false
    }
    fn has_ord(&self) -> bool {
        false
    }
    fn has_default(&self) -> bool {
        false
    }
    fn has_deref(&self) -> bool {
        false
    }
}

impl<T> Fallback for Probe<T> {}

impl<T: fmt::Display> Probe<T> {
    fn has_display(&self) -> bool {
        true
    }
}

impl<T: PartialEq> Probe<T> {
    fn has_eq(&self) -> bool {
        true
    }
}

impl<T: std::hash::Hash> Probe<T> {
    fn has_hash(&self) -> bool {
        true
    }
}

impl<T: PartialOrd> Probe<T> {
    fn has_ord(&self) -> bool {
        true
    }
}

impl<T: Default> Probe<T> {
    fn has_default(&self) -> bool {
        true
    }
}

impl<T: std::ops::Deref> Probe<T> {
    fn has_deref(&self) -> bool {
        true
    }
}

#[test]
fn a_secret_has_no_display_and_no_comparison() {
    // S14
    // The two `compile_fail` examples on `Secret` in src/secret.rs prove
    // that `format!("{}", secret)` and `secret == secret` do not compile.
    // This test checks the same, and the other traits left out on
    // purpose, without a compile error.
    let string = Probe::<String>(PhantomData);
    assert!(string.has_display());
    assert!(string.has_eq());
    assert!(string.has_hash());
    assert!(string.has_ord());
    assert!(string.has_default());
    assert!(string.has_deref());

    let secret = Probe::<Secret<String>>(PhantomData);
    assert!(!secret.has_display());
    assert!(!secret.has_eq());
    assert!(!secret.has_hash());
    assert!(!secret.has_ord());
    assert!(!secret.has_default());
    assert!(!secret.has_deref());

    let bytes = Probe::<Secret<Vec<u8>>>(PhantomData);
    assert!(!bytes.has_display());
    assert!(!bytes.has_eq());
    assert!(!bytes.has_hash());
    assert!(!bytes.has_deref());

    let array = Probe::<Secret<[u8; 32]>>(PhantomData);
    assert!(!array.has_eq());
    assert!(!array.has_default());
}

#[test]
fn secret_and_wipe_are_send_and_sync() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<Secret<Vec<u8>>>();
    send_sync::<Secret<String>>();
    send_sync::<Secret<[u8; 32]>>();
}

#[test]
fn a_type_of_your_own_can_be_a_secret() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Keys {
        signing: Vec<u8>,
        wipes: Arc<AtomicUsize>,
    }
    impl Wipe for Keys {
        fn wipe(&mut self) {
            self.signing.wipe();
            self.wipes.fetch_add(1, Ordering::SeqCst);
        }
    }

    let wipes = Arc::new(AtomicUsize::new(0));
    let secret = Secret::new(Keys {
        signing: vec![1, 2, 3],
        wipes: Arc::clone(&wipes),
    });
    assert_eq!(format!("{secret:?}"), "Secret([redacted])");
    assert_eq!(secret.expose().signing, [1, 2, 3]);
    assert_eq!(wipes.load(Ordering::SeqCst), 0);
    // Dropping the secret wipes it, exactly once.
    drop(secret);
    assert_eq!(wipes.load(Ordering::SeqCst), 1);
}
