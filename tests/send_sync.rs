// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Compile-time checks of what every public type promises: `Send`,
//! `Sync`, `Clone`, `Copy`, `'static`, and its size where the plan names
//! one. If a type loses one of these, this file stops compiling.
//!
//! It also checks what must **not** be there. `Secret` has no `Display`,
//! no `PartialEq`, no `Deref` and no `Hash`, so that a secret cannot be
//! printed, compared with `==` or passed on by accident; a `ScopeGuard`
//! must stay on its thread. A test cannot ask "is this trait missing"
//! with a plain bound, so `assert_not_impl!` below does it with a method
//! call that the compiler can only resolve when the trait is missing.

use std::fmt;
use std::hash::Hash;
use std::mem::size_of;
use std::ops::{Deref, DerefMut};
use std::panic::{RefUnwindSafe, UnwindSafe};

use xbase::error::Chain;
use xbase::log::{
    DebugValue, DisplayValue, Field, FlushGuard, JsonSink, Level, LevelFilter, Logger, MemorySink,
    Record, ScopeGuard, Sink, Stats, TextSink, Value,
};
use xbase::ulid::UlidGenerator;
use xbase::uuid::{UuidV7Generator, Variant, Version};
use xbase::{Attr, Error, ErrorKind, Report, Result, Secret, Ulid, Uuid, base32, base64, hex};

/// A plain value: copied freely, shared between threads, kept for ever.
fn copyable<T: Copy + Send + Sync + Unpin + UnwindSafe + RefUnwindSafe + 'static>() {}
/// A value that can be cloned and shared between threads.
fn value<T: Clone + Send + Sync + 'static>() {}
/// Something that can be moved to and shared with another thread.
fn shared<T: Send + Sync + 'static>() {}
/// As `shared`, for types that borrow.
fn shared_borrowing<T: Send + Sync>() {}

/// Fails to compile when the type implements the trait.
///
/// How it works: `Probe` is implemented for every type with the marker
/// `()`, and once more, with the marker `Has`, for the types that
/// implement the trait. `<T as Probe<_>>::check` can be resolved only
/// when exactly one of the two applies, which is when the trait is
/// missing.
macro_rules! assert_not_impl {
    ($type:ty: $($bound:tt)+) => {{
        trait Probe<Marker> {
            fn check() {}
        }
        impl<T: ?Sized> Probe<()> for T {}
        #[allow(dead_code)]
        struct Has;
        impl<T: ?Sized + $($bound)+> Probe<Has> for T {}
        <$type as Probe<_>>::check();
    }};
}

#[test]
fn plain_values_are_copy_send_sync() {
    copyable::<ErrorKind>();
    copyable::<base64::Padding>();
    copyable::<hex::Hex>();
    copyable::<base64::Base64>();
    copyable::<base32::Base32>();
    copyable::<Uuid>();
    copyable::<Version>();
    copyable::<Variant>();
    copyable::<Ulid>();
    copyable::<Level>();
    copyable::<LevelFilter>();
    copyable::<Stats>();
}

#[test]
fn errors_are_clone_send_sync_static_and_one_pointer_wide() {
    // E15
    value::<Error>();
    value::<Attr>();
    shared::<ErrorKind>();
    shared_borrowing::<Report<'_>>();
    // A `Chain` walks causes as `&dyn Error`, which says nothing about
    // threads, so the iterator stays on the thread that made it.
    assert_not_impl!(Chain<'static>: Send);
    fn report_is_copy<T: Copy>() {}
    report_is_copy::<Report<'static>>();
    fn chain_is_clone<T: Clone>() {}
    chain_is_clone::<Chain<'static>>();

    // E16
    assert_eq!(size_of::<Error>(), size_of::<usize>());
    assert_eq!(size_of::<Result<()>>(), size_of::<usize>());
    assert_eq!(size_of::<Option<Error>>(), size_of::<usize>());
    assert!(size_of::<Result<u64>>() <= 2 * size_of::<u64>());

    // E24: an `Error` goes into the boxed error of other code.
    fn boxed(error: Error) -> Box<dyn std::error::Error + Send + Sync + 'static> {
        error.into()
    }
    let _ = boxed;
    fn question_mark() -> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
        Err(Error::internal("app.a.b", "m"))?
    }
    assert!(question_mark().is_err());

    // An error does not compare and does not hash: two errors with the
    // same text are not "the same error".
    assert_not_impl!(Error: PartialEq);
    assert_not_impl!(Error: Hash);
    assert_not_impl!(Error: Default);
    assert_not_impl!(Error: Copy);
}

#[test]
fn ids_are_sixteen_bytes() {
    assert_eq!(size_of::<Uuid>(), 16);
    assert_eq!(size_of::<Ulid>(), 16);
    assert_eq!(size_of::<Option<Version>>(), 1);
    fn ordered<T: Ord + Hash + Default + fmt::Display + fmt::Debug>() {}
    ordered::<Uuid>();
    ordered::<Ulid>();

    // The generators hold state: they move between threads, and one
    // can be shared behind a lock. They are not `Clone`: a copy would
    // hand out the same IDs again.
    shared::<UuidV7Generator>();
    shared::<UlidGenerator>();
    assert_not_impl!(UuidV7Generator: Clone);
    assert_not_impl!(UlidGenerator: Clone);
    assert_not_impl!(Uuid: Deref);
    assert_not_impl!(Ulid: Deref);
}

#[test]
fn secrets_move_between_threads_and_cannot_be_printed() {
    value::<Secret<Vec<u8>>>();
    value::<Secret<String>>();
    value::<Secret<Box<[u8]>>>();
    value::<Secret<[u8; 32]>>();
    value::<Secret<u64>>();
    fn debug<T: fmt::Debug>() {}
    debug::<Secret<Vec<u8>>>();

    // Proposal 3.2 and 5.9: deliberately not implemented.
    assert_not_impl!(Secret<String>: fmt::Display);
    assert_not_impl!(Secret<Vec<u8>>: fmt::Display);
    assert_not_impl!(Secret<Vec<u8>>: PartialEq);
    assert_not_impl!(Secret<[u8; 32]>: PartialEq);
    assert_not_impl!(Secret<Vec<u8>>: Eq);
    assert_not_impl!(Secret<Vec<u8>>: Hash);
    assert_not_impl!(Secret<Vec<u8>>: PartialOrd);
    assert_not_impl!(Secret<Vec<u8>>: Default);
    assert_not_impl!(Secret<String>: Default);
    assert_not_impl!(Secret<Vec<u8>>: Deref);
    assert_not_impl!(Secret<Vec<u8>>: DerefMut);
    assert_not_impl!(Secret<String>: Deref);
    assert_not_impl!(Secret<Vec<u8>>: AsRef<[u8]>);
    assert_not_impl!(Secret<String>: AsRef<str>);
    assert_not_impl!(Secret<String>: std::borrow::Borrow<str>);
    assert_not_impl!(Secret<String>: fmt::LowerHex);
    assert_not_impl!(Secret<u64>: fmt::LowerHex);
    assert_not_impl!(Secret<u64>: fmt::Display);
    // A copy would be one more place that is never wiped.
    assert_not_impl!(Secret<u64>: Copy);
    assert_not_impl!(Secret<[u8; 32]>: Copy);
    // There is no way to take the value out without the word `expose`.
    assert_not_impl!(Secret<Vec<u8>>: Into<Vec<u8>>);
    assert_not_impl!(Secret<String>: Into<String>);
    assert_not_impl!(Secret<String>: ToString);

    // `hex::display` is for printing; its `Debug` holds no data, and it
    // only borrows.
    shared_borrowing::<hex::Display<'_>>();
}

#[test]
fn the_macro_that_checks_for_a_missing_trait_works() {
    // It accepts what is missing ...
    assert_not_impl!(String: Copy);
    assert_not_impl!(std::rc::Rc<u8>: Send);
    assert_not_impl!(std::cell::Cell<u8>: Sync);
    // ... and the other half, "it refuses what is there", cannot be
    // run in a test: it is a compile error. It was checked by hand when
    // this file was written (`assert_not_impl!(String: Clone)` gives
    // error E0283, "type annotations needed"), and the plain bounds of
    // this file show the positive side for the same types.
    value::<String>();
}

#[test]
fn log_types() {
    // Loggers and sinks are shared between threads.
    value::<Logger>();
    value::<MemorySink>();
    shared::<TextSink>();
    shared::<JsonSink>();
    fn sink_objects_are_shared<T: ?Sized + Send + Sync>() {}
    sink_objects_are_shared::<dyn Sink>();
    shared::<Box<dyn Sink>>();
    shared::<std::sync::Arc<dyn Sink>>();
    // A sink owns a writer; a copy of a sink would be a second writer
    // to the same place with a lock of its own.
    assert_not_impl!(TextSink: Clone);
    assert_not_impl!(JsonSink: Clone);

    // A flush guard may be handed to another thread.
    shared::<FlushGuard>();
    assert_not_impl!(FlushGuard: Clone);

    // A scope belongs to the thread that opened it.
    assert_not_impl!(ScopeGuard: Send);
    assert_not_impl!(ScopeGuard: Sync);
    assert_not_impl!(ScopeGuard: Clone);

    // Values, fields and records borrow from the caller and hold
    // `dyn Display` values of any type, so they stay on the thread of
    // the log call. A sink that wants to keep something formats it.
    fn cloneable<T: Clone>() {}
    cloneable::<Value<'static>>();
    cloneable::<Field<'static>>();
    fn copy<T: Copy>() {}
    copy::<DisplayValue<'static>>();
    copy::<DebugValue<'static>>();
    assert_not_impl!(Value<'static>: Send);
    assert_not_impl!(Value<'static>: Sync);
    assert_not_impl!(Field<'static>: Send);
    assert_not_impl!(Record<'static>: Send);
    assert_not_impl!(Record<'static>: Sync);
    assert_not_impl!(Record<'static>: Clone);
    assert_not_impl!(DisplayValue<'static>: Send);
    assert_not_impl!(DebugValue<'static>: Send);
    // A value has no `Debug` of its own: printing one is the work of a
    // sink, which escapes and cuts.
    assert_not_impl!(Value<'static>: fmt::Debug);
    assert_not_impl!(Value<'static>: fmt::Display);
    assert_not_impl!(Field<'static>: fmt::Debug);
    assert_not_impl!(Record<'static>: fmt::Debug);
    assert_not_impl!(DisplayValue<'static>: fmt::Display);
    assert_not_impl!(DebugValue<'static>: fmt::Debug);
}

#[test]
fn values_cross_threads_for_real() {
    // The bounds above, used: each value is made here, moved to another
    // thread, used there and sent back.
    let error = Error::invalid_input("app.a.b", "m").with_attr("n", 1u8);
    let secret = Secret::new(vec![1u8, 2, 3]);
    let logger = Logger::new(MemorySink::text());
    let uuid = Uuid::from_u128(7);
    let ulid = Ulid::from_u128(7);
    let mut uuids = UuidV7Generator::new();
    let mut ulids = UlidGenerator::new();
    let handle = std::thread::spawn(move || {
        let a = uuids.next_from_parts(1, [0; 10]).map(|id| id > uuid);
        let b = ulids.next_from_parts(1, 0).map(|id| id > ulid);
        logger.log(Level::Info, "t", &"m", &[]);
        (error.clone(), secret.clone(), a, b)
    });
    let (error, secret, a, b) = handle.join().unwrap();
    assert_eq!(error.code(), "app.a.b");
    assert_eq!(secret.expose(), &[1, 2, 3]);
    assert!(a.unwrap());
    assert!(b.unwrap());
}
