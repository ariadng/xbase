// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The six macros, used the way another crate uses them: by their full
//! path, with nothing imported at the top of the file.
//!
//! Every test logs to a scoped logger of its own thread, so the tests
//! can run side by side.

// Deliberately no `use xbase::...` here: G53 asks that the macros need
// none. The helpers below name everything by its full path.

/// One value as text, the way this file's sink writes it.
fn show(value: &xbase::log::Value<'_>) -> String {
    use xbase::log::Value;
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::I64(n) => n.to_string(),
        Value::U64(n) => n.to_string(),
        Value::F64(x) => format!("{x:?}"),
        Value::F32(x) => format!("{x:?}"),
        Value::Str(s) => format!("'{s}'"),
        Value::Bytes(bytes) => format!("{bytes:02x?}"),
        Value::Display(shown) => format!("<{shown}>"),
        Value::Debug(shown) => format!("{shown:?}"),
        Value::Error(error) => format!("error({error})"),
        Value::Redacted => "[redacted]".to_string(),
        _ => "?".to_string(),
    }
}

/// The small sink of this file: it keeps each record as one text.
#[derive(Clone, Default)]
struct Keep(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl Keep {
    fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn last(&self) -> String {
        self.lines().pop().expect("a record was written")
    }
}

impl xbase::log::Sink for Keep {
    fn write(&self, record: &xbase::log::Record<'_>) -> xbase::Result<()> {
        let mut line = format!(
            "{} {} {}",
            record.level(),
            record.target(),
            record.message()
        );
        for field in record.fields() {
            line.push_str(&format!(" {}={}", field.key(), show(field.value())));
        }
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(line);
        Ok(())
    }
}

/// A scoped logger at `Trace` for the calling thread, and its lines.
fn capture() -> (Keep, xbase::log::ScopeGuard) {
    let keep = Keep::default();
    let logger = xbase::log::Logger::new(keep.clone()).with_level(xbase::log::LevelFilter::Trace);
    (keep, xbase::log::scoped(logger))
}

struct User {
    first: &'static str,
}

impl User {
    fn name(&self) -> String {
        format!("{} Example", self.first)
    }
}

#[test]
fn zero_one_and_many_fields() {
    // G51
    let (keep, _scope) = capture();
    xbase::info!(target: "t", "none");
    assert_eq!(keep.last(), "INFO t none");
    xbase::info!(target: "t", "none",);
    assert_eq!(keep.last(), "INFO t none");
    xbase::info!(target: "t", "one", a = 1);
    assert_eq!(keep.last(), "INFO t one a=1");
    xbase::info!(target: "t", "one", a = 1,);
    assert_eq!(keep.last(), "INFO t one a=1");
    xbase::info!(target: "t", "two", a = 1, b = "x");
    assert_eq!(keep.last(), "INFO t two a=1 b='x'");
    xbase::info!(
        target: "t",
        "twenty",
        f01 = 1,
        f02 = 2,
        f03 = 3,
        f04 = 4,
        f05 = 5,
        f06 = 6,
        f07 = 7,
        f08 = 8,
        f09 = 9,
        f10 = 10,
        f11 = 11,
        f12 = 12,
        f13 = 13,
        f14 = 14,
        f15 = 15,
        f16 = 16,
        f17 = 17,
        f18 = 18,
        f19 = 19,
        f20 = 20,
    );
    let twenty: String = (1..=20).map(|n| format!(" f{n:02}={n}")).collect();
    assert_eq!(keep.last(), format!("INFO t twenty{twenty}"));

    // The same without a target, and with `log!`.
    xbase::warn!("none");
    xbase::warn!("none",);
    xbase::warn!("one", a = 1);
    xbase::warn!("one", a = 1,);
    xbase::log!(xbase::log::Level::Warn, "none");
    xbase::log!(xbase::log::Level::Warn, "none",);
    xbase::log!(xbase::log::Level::Warn, "one", a = 1);
    xbase::log!(xbase::log::Level::Warn, "one", a = 1,);
    xbase::log!(target: "t", xbase::log::Level::Warn, "none");
    xbase::log!(target: "t", xbase::log::Level::Warn, "none",);
    xbase::log!(target: "t", xbase::log::Level::Warn, "one", a = 1);
    xbase::log!(target: "t", xbase::log::Level::Warn, "one", a = 1,);
    assert_eq!(keep.lines().len(), 6 + 12);
    assert_eq!(keep.last(), "WARN t one a=1");
}

#[test]
fn every_macro_has_its_level() {
    let (keep, _scope) = capture();
    xbase::trace!(target: "t", "m");
    xbase::debug!(target: "t", "m");
    xbase::info!(target: "t", "m");
    xbase::warn!(target: "t", "m");
    xbase::error!(target: "t", "m");
    for level in [
        xbase::log::Level::Trace,
        xbase::log::Level::Debug,
        xbase::log::Level::Info,
        xbase::log::Level::Warn,
        xbase::log::Level::Error,
    ] {
        xbase::log!(target: "t", level, "m");
    }
    let names = [
        "TRACE t m",
        "DEBUG t m",
        "INFO t m",
        "WARN t m",
        "ERROR t m",
    ];
    let twice: Vec<&str> = names.iter().chain(&names).copied().collect();
    assert_eq!(keep.lines(), twice);
}

#[test]
fn the_target() {
    // G52
    let (keep, _scope) = capture();
    xbase::info!(target: "x", "m");
    assert_eq!(keep.last(), "INFO x m");

    // The default is the module path of the caller.
    xbase::info!("m");
    assert_eq!(keep.last(), "INFO log_macros m");
    assert_eq!(module_path!(), "log_macros");
    inner::deeper::log_here();
    assert_eq!(keep.last(), "INFO log_macros::inner::deeper m");

    // The target is any expression that gives text.
    const AUDIT: &str = "audit";
    xbase::warn!(target: AUDIT, "m");
    assert_eq!(keep.last(), "WARN audit m");
    let owned = String::from("owned");
    xbase::warn!(target: owned, "m");
    assert_eq!(keep.last(), "WARN owned m");
    xbase::warn!(target: &owned, "m");
    assert_eq!(keep.last(), "WARN owned m");
    xbase::warn!(target: owned.as_str(), "m", a = 1);
    assert_eq!(keep.last(), "WARN owned m a=1");
    xbase::warn!(target: if owned.is_empty() { "empty" } else { "full" }, "m");
    assert_eq!(keep.last(), "WARN full m");
    xbase::warn!(target: format!("{}::{}", "a", "b"), "m");
    assert_eq!(keep.last(), "WARN a::b m");
    xbase::warn!(target: "", "m");
    assert_eq!(keep.last(), "WARN  m");
    xbase::log!(target: concat!("a", ".", "b"), xbase::log::Level::Error, "m", k = true);
    assert_eq!(keep.last(), "ERROR a.b m k=true");
    drop(owned); // only borrowed above

    // Things named `target` are not taken for the `target:` form.
    let target = "a variable named target";
    xbase::info!(target);
    assert_eq!(keep.last(), "INFO log_macros a variable named target");
    xbase::info!(target, target = target);
    assert_eq!(
        keep.last(),
        "INFO log_macros a variable named target target='a variable named target'"
    );
    xbase::info!(target: target, target, target = 1);
    assert_eq!(
        keep.last(),
        "INFO a variable named target a variable named target target=1"
    );
    xbase::info!(target::NAME);
    assert_eq!(
        keep.last(),
        "INFO log_macros a constant in a module named target"
    );
    let level = xbase::log::Level::Error;
    xbase::log!(level, target);
    assert_eq!(keep.last(), "ERROR log_macros a variable named target");
}

mod target {
    pub const NAME: &str = "a constant in a module named target";
}

mod inner {
    pub mod deeper {
        pub fn log_here() {
            xbase::info!("m");
        }
    }
}

/// A module whose own names are the names the macros use inside.
mod hygiene {
    #![allow(dead_code, non_upper_case_globals, non_camel_case_types)]

    pub mod log {
        pub fn enabled() -> ! {
            panic!("the macro used the caller's `log` module")
        }
        pub fn __log() {}
        pub fn __enabled() {}
        pub fn __key() {}
    }
    pub mod core {}
    pub mod std {}
    pub mod xbase {}
    pub struct Level;
    pub struct LevelFilter;
    pub struct Field;
    pub struct Value;
    pub struct Logger;
    pub struct Record;
    pub trait ToValue {
        fn to_value(&self) -> u8 {
            0
        }
    }
    impl ToValue for i32 {}
    impl ToValue for &str {}
    pub trait AsRef {}
    pub trait Display {}
    pub fn stringify() {}
    pub fn module_path() {}
    pub fn enabled() {}
    // A `let level = ..` inside the macros would be read as a pattern
    // that names these, and would not compile.
    pub const level: u8 = 3;
    pub static logger: u8 = 4;
    pub const lvl: u8 = 5;
    pub struct target;
    pub struct message;

    #[allow(unused_macros)]
    macro_rules! log {
        ($($anything:tt)*) => {
            compile_error!("the macro used the caller's `log!`")
        };
    }
    #[allow(unused_macros)]
    macro_rules! stringify {
        ($($anything:tt)*) => {
            compile_error!("the macro used the caller's `stringify!`")
        };
    }
    #[allow(unused_macros)]
    macro_rules! module_path {
        ($($anything:tt)*) => {
            compile_error!("the macro used the caller's `module_path!`")
        };
    }

    pub fn log_everything() {
        // `::xbase` because this module has a `xbase` of its own.
        ::xbase::trace!("m", a = 1);
        ::xbase::debug!("m", a = "x");
        ::xbase::info!("m", level = 1, a = 2);
        ::xbase::warn!(target: "t", "m", a = 1);
        ::xbase::error!("m");
        ::xbase::log!(::xbase::log::Level::Info, "m", a = 1);
        ::xbase::log!(target: "t", ::xbase::log::Level::Info, "m", a = 1,);
    }
}

/// Finding B10 of the wave 1 review: a caller with a type named `str`
/// broke every macro call, because the macros wrote `AsRef::<str>`.
/// Each module below has one more name of its own that the macros, or
/// the standard prelude, also use. The test is that it compiles.
mod shadowed {
    #![allow(
        dead_code,
        non_camel_case_types,
        non_snake_case,
        non_upper_case_globals
    )]

    /// What every module below logs, once per form of the macros.
    macro_rules! log_all {
        () => {
            ::xbase::trace!("m");
            ::xbase::debug!("m", a = 1);
            ::xbase::info!(target: "t", "m", a = 1, b = "x");
            ::xbase::warn!("m", a = 1,);
            ::xbase::error!(target: "t", "m");
            ::xbase::log!(::xbase::log::Level::Info, "m", a = 1);
            ::xbase::log!(target: "t", ::xbase::log::Level::Info, "m");
        };
    }

    pub mod type_str {
        pub struct str;
        pub fn run() {
            log_all!();
        }
    }
    pub mod type_string {
        pub struct String;
        pub fn run() {
            log_all!();
        }
    }
    pub mod type_option {
        pub struct Option;
        pub struct Some;
        pub struct None;
        pub fn run() {
            log_all!();
        }
    }
    pub mod type_result {
        pub struct Result;
        pub struct Ok;
        pub struct Err;
        pub fn run() {
            log_all!();
        }
    }
    pub mod primitive_names {
        pub struct bool;
        pub struct char;
        pub struct u8;
        pub struct u16;
        pub struct u32;
        pub struct u64;
        pub struct usize;
        pub struct i8;
        pub struct i16;
        pub struct i32;
        pub struct i64;
        pub struct isize;
        pub struct f32;
        pub struct f64;
        pub fn run() {
            log_all!();
        }
    }
    pub mod functions_and_constants {
        // Values with the names of the prelude's variants and of types.
        pub fn Some() {}
        pub fn Ok() {}
        pub fn Err() {}
        pub const None: () = ();
        pub fn format_args() {}
        pub fn module_path() {}
        pub fn stringify() {}
        pub fn str() {}
        pub fn bool() {}
        pub fn u8() {}
        pub fn run() {
            log_all!();
        }
    }
    pub mod macros_of_its_own {
        #[allow(unused_macros)]
        macro_rules! format_args {
            ($($anything:tt)*) => {
                compile_error!("the macro used the caller's `format_args!`")
            };
        }
        #[allow(unused_macros)]
        macro_rules! module_path {
            ($($anything:tt)*) => {
                compile_error!("the macro used the caller's `module_path!`")
            };
        }
        #[allow(unused_macros)]
        macro_rules! stringify {
            ($($anything:tt)*) => {
                compile_error!("the macro used the caller's `stringify!`")
            };
        }
        #[allow(unused_macros)]
        macro_rules! concat {
            ($($anything:tt)*) => {
                compile_error!("the macro used the caller's `concat!`")
            };
        }
        pub fn run() {
            log_all!();
        }
    }
    pub mod modules_core_and_std {
        // The macros write `::core`, which is the crate, not this.
        pub mod core {
            pub mod convert {}
            pub mod primitive {}
        }
        pub mod std {}
        pub mod alloc {}
        pub fn run() {
            log_all!();
        }
    }
    pub mod traits_of_its_own {
        pub trait AsRef {}
        pub trait ToValue {}
        pub trait Display {}
        pub trait Into {}
        pub trait From {}
        pub fn run() {
            log_all!();
        }
    }
}

#[test]
fn the_macros_do_not_mind_a_caller_that_shadows_std_names() {
    // G68 (a new item; see docs/review/wave1-fixes-errors-logging.md)
    // G53, widened by finding B10 of the wave 1 review.
    let (keep, _scope) = capture();
    let runs: [(&str, fn()); 9] = [
        ("type_str", shadowed::type_str::run),
        ("type_string", shadowed::type_string::run),
        ("type_option", shadowed::type_option::run),
        ("type_result", shadowed::type_result::run),
        ("primitive_names", shadowed::primitive_names::run),
        (
            "functions_and_constants",
            shadowed::functions_and_constants::run,
        ),
        ("macros_of_its_own", shadowed::macros_of_its_own::run),
        ("modules_core_and_std", shadowed::modules_core_and_std::run),
        ("traits_of_its_own", shadowed::traits_of_its_own::run),
    ];
    for (name, run) in runs {
        let before = keep.lines().len();
        run();
        let lines = keep.lines();
        let path = format!("log_macros::shadowed::{name}");
        assert_eq!(
            lines[before..],
            [
                format!("TRACE {path} m"),
                format!("DEBUG {path} m a=1"),
                "INFO t m a=1 b='x'".to_string(),
                format!("WARN {path} m a=1"),
                "ERROR t m".to_string(),
                format!("INFO {path} m a=1"),
                "INFO t m".to_string(),
            ],
            "{name}"
        );
    }
}

#[test]
fn the_macros_need_no_imports_and_do_not_mind_local_names() {
    // G53, G56
    let (keep, _scope) = capture();
    hygiene::log_everything();
    assert_eq!(
        keep.lines(),
        [
            "TRACE log_macros::hygiene m a=1",
            "DEBUG log_macros::hygiene m a='x'",
            "INFO log_macros::hygiene m level=1 a=2",
            "WARN t m a=1",
            "ERROR log_macros::hygiene m",
            "INFO log_macros::hygiene m a=1",
            "INFO t m a=1",
        ]
    );
}

#[test]
fn local_variables_with_the_names_the_macros_use() {
    // G56: also constants, statics and unit structs with such names; see `mod hygiene`.
    // G53: names inside the macros do not capture the caller's.
    let (keep, _scope) = capture();
    let level = 7;
    let logger = "mine";
    let message = "text";
    let fields = 2u8;
    let target = "tgt";
    let key = 'k';
    let value = 1.5;
    xbase::info!(
        target: target,
        message,
        level = level,
        logger = logger,
        message = message,
        fields = fields,
        target = target,
        key = key,
        value = value,
    );
    assert_eq!(
        keep.last(),
        "INFO tgt text level=7 logger='mine' message='text' fields=2 target='tgt' key=<k> value=1.5"
    );
    // The names are untouched afterwards.
    assert_eq!(
        (level, logger, message, fields, target, key, value),
        (7, "mine", "text", 2, "tgt", 'k', 1.5)
    );

    // A shadowed name: the innermost one is logged.
    let n = 1;
    {
        let n = "shadow";
        xbase::info!(target: "t", "m", n = n);
    }
    assert_eq!(keep.last(), "INFO t m n='shadow'");
    xbase::info!(target: "t", "m", n = n);
    assert_eq!(keep.last(), "INFO t m n=1");
}

#[test]
fn value_expressions_may_borrow_temporaries() {
    // G54
    let (keep, _scope) = capture();
    let user = User { first: "Alice" };
    xbase::info!(target: "t", "m", name = user.name());
    assert_eq!(keep.last(), "INFO t m name='Alice Example'");
    xbase::info!(target: "t", "m", name = user.name().as_str());
    assert_eq!(keep.last(), "INFO t m name='Alice Example'");
    xbase::info!(target: "t", "m", name = user.name().to_uppercase().trim());
    assert_eq!(keep.last(), "INFO t m name='ALICE EXAMPLE'");
    xbase::info!(
        target: "t",
        "m",
        shown = xbase::log::display(&user.name().len()),
        list = xbase::log::debug(&vec![user.name().len(), 2]),
        first = user.name().chars().next(),
        text = format!("{}!", user.first),
        slice = &user.name()[..5],
    );
    assert_eq!(
        keep.last(),
        "INFO t m shown=<13> list=[13, 2] first=<A> text='Alice!' slice='Alice'"
    );
    // A temporary as the message and as the target.
    xbase::info!(target: user.name(), user.name());
    assert_eq!(keep.last(), "INFO Alice Example Alice Example");
    xbase::info!(target: user.name().as_str(), user.name().as_str());
    assert_eq!(keep.last(), "INFO Alice Example Alice Example");
    xbase::info!(format_args!(
        "{} has {} letters",
        user.name(),
        user.name().len()
    ));
    assert_eq!(keep.last(), "INFO log_macros Alice Example has 13 letters");
}

#[test]
fn nothing_is_moved() {
    // G54: values, message and target are borrowed.
    let (keep, _scope) = capture();
    let name = String::from("alice");
    let token = xbase::Secret::new(String::from("hunter2"));
    let error = xbase::Error::internal("app.db.down", "the database is down");
    let list = vec![1, 2];
    let maybe = Some(String::from("x"));
    for _ in 0..2 {
        xbase::error!(
            target: name,
            name,
            name = name,
            token = token,
            error = error,
            list = xbase::log::debug(&list),
            maybe = maybe,
        );
    }
    assert_eq!(
        keep.last(),
        "ERROR alice alice name='alice' token=[redacted] error=error(the database is down) list=[1, 2] maybe='x'"
    );
    assert_eq!(name, "alice");
    assert_eq!(token.expose(), "hunter2");
    assert_eq!(error.code(), "app.db.down");
    assert_eq!((list.len(), maybe.as_deref()), (2, Some("x")));
}

#[test]
fn the_message_is_any_display_value() {
    // G55
    let (keep, _scope) = capture();
    let owned = String::from("a String");
    let elapsed = 12;
    xbase::info!(target: "t", "a &str");
    assert_eq!(keep.last(), "INFO t a &str");
    xbase::info!(target: "t", owned);
    assert_eq!(keep.last(), "INFO t a String");
    xbase::info!(target: "t", &owned);
    assert_eq!(keep.last(), "INFO t a String");
    xbase::info!(target: "t", owned.as_str());
    assert_eq!(keep.last(), "INFO t a String");
    xbase::info!(target: "t", String::from("made in place"));
    assert_eq!(keep.last(), "INFO t made in place");
    xbase::info!(target: "t", format_args!("took {} ms", elapsed));
    assert_eq!(keep.last(), "INFO t took 12 ms");
    xbase::info!(target: "t", format_args!("took {elapsed} ms"), unit = "ms");
    assert_eq!(keep.last(), "INFO t took 12 ms unit='ms'");
    xbase::info!(target: "t", format!("took {elapsed} ms"));
    assert_eq!(keep.last(), "INFO t took 12 ms");
    xbase::info!(target: "t", 42);
    assert_eq!(keep.last(), "INFO t 42");
    xbase::info!(target: "t", 1 + 2, sum = 1 + 2);
    assert_eq!(keep.last(), "INFO t 3 sum=3");
    xbase::info!(target: "t", 'c');
    assert_eq!(keep.last(), "INFO t c");
    xbase::info!(target: "t", true);
    assert_eq!(keep.last(), "INFO t true");
    xbase::info!(target: "t", std::net::Ipv4Addr::LOCALHOST);
    assert_eq!(keep.last(), "INFO t 127.0.0.1");
    xbase::info!(target: "t", xbase::log::Level::Warn);
    assert_eq!(keep.last(), "INFO t WARN");
    xbase::info!(target: "t", xbase::Error::internal("app.x.y", "an error as the message"));
    assert_eq!(keep.last(), "INFO t an error as the message");
    xbase::info!(target: "t", std::borrow::Cow::Borrowed("a Cow"));
    assert_eq!(keep.last(), "INFO t a Cow");
    xbase::info!(target: "t", if elapsed > 10 { "slow" } else { "fast" });
    assert_eq!(keep.last(), "INFO t slow");
    let boxed: Box<dyn std::fmt::Display> = Box::new(7u8);
    xbase::info!(target: "t", boxed);
    assert_eq!(keep.last(), "INFO t 7");
    const TEXT: &str = "a constant";
    xbase::info!(target: "t", TEXT);
    assert_eq!(keep.last(), "INFO t a constant");
    xbase::info!(target: "t", concat!("a", "b"));
    assert_eq!(keep.last(), "INFO t ab");
    // Braces in a message are text, not places for arguments.
    xbase::info!(target: "t", "100% {} {name} {{", name = "x");
    assert_eq!(keep.last(), "INFO t 100% {} {name} {{ name='x'");
    xbase::info!(target: "t", "");
    assert_eq!(keep.last(), "INFO t ");
}

#[test]
fn the_common_value_types_are_accepted() {
    // G19
    let (keep, _scope) = capture();
    let owned = String::from("owned");
    let none: Option<&str> = None;
    xbase::info!(
        target: "t",
        "m",
        flag = true,
        letter = 'x',
        text = "str",
        owned = owned,
        borrowed = &owned,
        none = none,
        nothing = None::<u8>,
        some = Some(5u8),
        some_text = Some("y"),
        single = 1.5f32,
        size = 7usize,
    );
    assert_eq!(
        keep.last(),
        "INFO t m flag=true letter=<x> text='str' owned='owned' borrowed='owned' none=null \
         nothing=null some=5 some_text='y' single=1.5 size=7"
    );
    // The sink above writes `null` itself. What the built-in sinks
    // write for `None`, word for word: `null` in both. (The edge-case
    // audit found that `nil` passed this test.)
    {
        use xbase::log::{Field, Level, Logger, MemorySink, ToValue};
        let fields = [
            Field::new("none", none.to_value()),
            Field::new("nothing", None::<u8>.to_value()),
            Field::new("some", Some(5u8).to_value()),
            Field::new("some_text", Some("y").to_value()),
        ];
        let text = MemorySink::text();
        Logger::new(text.clone()).log(Level::Info, "t", &"m", &fields);
        assert_eq!(
            text.lines(),
            ["INFO  t \"m\" none=null nothing=null some=5 some_text=y"]
        );
        let json = MemorySink::json();
        Logger::new(json.clone()).log(Level::Info, "t", &"m", &fields);
        assert_eq!(
            json.lines(),
            [
                "{\"level\":\"info\",\"target\":\"t\",\"msg\":\"m\",\"none\":null,\
              \"nothing\":null,\"some\":5,\"some_text\":\"y\"}"
            ]
        );
    }

    xbase::info!(
        target: "t",
        "numbers",
        a = -1i8,
        b = -2i16,
        c = -3i32,
        d = i64::MIN,
        e = -5isize,
        f = 6u8,
        g = 7u16,
        h = 8u32,
        i = u64::MAX,
        j = 10usize,
        k = 0.1f64,
        l = f64::NAN,
        m = -0.0,
        untyped = 11,
        float = 2.5,
    );
    assert_eq!(
        keep.last(),
        "INFO t numbers a=-1 b=-2 c=-3 d=-9223372036854775808 e=-5 f=6 g=7 h=8 \
         i=18446744073709551615 j=10 k=0.1 l=NaN m=-0.0 untyped=11 float=2.5"
    );

    let cow: std::borrow::Cow<'_, str> = std::borrow::Cow::Borrowed("cow");
    let error = xbase::Error::invalid_input("app.input.bad", "bad input");
    let addr = std::net::Ipv4Addr::LOCALHOST;
    xbase::info!(
        target: "t",
        "others",
        cow = cow,
        error = error,
        maybe_error = Some(&error),
        shown = xbase::log::display(&addr),
        debugged = xbase::log::debug(&Some(addr)),
        hidden = xbase::log::redacted(),
        raw = xbase::log::Value::Bytes(&[0, 255]),
        null = xbase::log::Value::Null,
    );
    assert_eq!(
        keep.last(),
        "INFO t others cow='cow' error=error(bad input) maybe_error=error(bad input) \
         shown=<127.0.0.1> debugged=Some(127.0.0.1) hidden=[redacted] raw=[00, ff] null=null"
    );
}

#[test]
fn a_secret_is_always_redacted() {
    let (keep, _scope) = capture();
    let token = xbase::Secret::new(String::from("hunter2"));
    let key = xbase::Secret::new(vec![0xde_u8, 0xad]);
    xbase::error!(
        target: "t",
        "request failed",
        token = token,
        by_ref = &token,
        harmless_name = token,
        maybe = Some(&token),
        key = key,
    );
    let line = keep.last();
    assert_eq!(
        line,
        "ERROR t request failed token=[redacted] by_ref=[redacted] harmless_name=[redacted] \
         maybe=[redacted] key=[redacted]"
    );
    assert!(!line.contains("hunter2"));
    // A secret cannot be the message: it has no `Display`. The message
    // itself is never searched for secrets.
    xbase::error!(target: "t", format_args!("len {}", token.expose().len()));
    assert_eq!(keep.last(), "ERROR t len 7");
}

#[test]
fn field_names() {
    // G57: a raw name gives the plain key.
    let (keep, _scope) = capture();
    // A raw name gives the plain key; keywords can be keys this way.
    xbase::info!(target: "t", "m", r#type = "a", r#match = 1, r#fn = true, r#async = 2);
    assert_eq!(keep.last(), "INFO t m type='a' match=1 fn=true async=2");
    // Names are kept as written, also when repeated; a sink renames.
    xbase::info!(target: "t", "m", a = 1, a = 2, _x = 3, CamelCase = 4, snake_case_9 = 5);
    assert_eq!(
        keep.last(),
        "INFO t m a=1 a=2 _x=3 CamelCase=4 snake_case_9=5"
    );
    xbase::info!(target: "t", "m", é = 1, 名前 = 2);
    assert_eq!(keep.last(), "INFO t m é=1 名前=2");
    // The names of the built-in parts of a line are plain names here.
    xbase::info!(target: "t", "m", ts = 1, level = 2, target = 3, msg = 4);
    assert_eq!(keep.last(), "INFO t m ts=1 level=2 target=3 msg=4");
}

#[test]
fn values_are_evaluated_once_and_only_when_enabled() {
    let keep = Keep::default();
    let logger = xbase::log::Logger::new(keep.clone()).with_level(xbase::log::LevelFilter::Warn);
    let _scope = xbase::log::scoped(logger.clone());
    let calls = std::cell::Cell::new(0u32);
    let bump = |value: u32| {
        calls.set(calls.get() + 1);
        value
    };

    // Below the level of the scoped logger: nothing is evaluated.
    xbase::trace!(target: "t", "m", v = bump(1));
    xbase::debug!(target: "t", format_args!("{}", bump(1)), v = bump(1));
    xbase::info!(target: { bump(1); "t" }, "m", v = bump(1), w = bump(2));
    xbase::log!(xbase::log::Level::Info, "m", v = bump(1));
    assert_eq!(calls.get(), 0);
    assert!(keep.lines().is_empty());

    // At or above it: each expression exactly once, left to right.
    let order = std::cell::RefCell::new(Vec::new());
    let note = |name: &'static str| {
        order.borrow_mut().push(name);
        name
    };
    xbase::warn!(target: note("target"), note("message"), a = note("a"), b = note("b"));
    assert_eq!(*order.borrow(), ["target", "message", "a", "b"]);
    assert_eq!(keep.last(), "WARN target message a='a' b='b'");
    xbase::error!(target: "t", "m", v = bump(5), w = bump(6));
    assert_eq!(calls.get(), 2);

    // The level of `log!` is evaluated once, enabled or not.
    let levels = std::cell::Cell::new(0u32);
    let pick = |level| {
        levels.set(levels.get() + 1);
        level
    };
    xbase::log!(pick(xbase::log::Level::Debug), "m", v = bump(1));
    xbase::log!(target: "t", pick(xbase::log::Level::Error), "m", v = bump(7));
    assert_eq!(levels.get(), 2);
    assert_eq!(calls.get(), 3);

    // Turned off: nothing again.
    logger.set_level(xbase::log::LevelFilter::Off);
    xbase::error!(target: "t", "m", v = bump(1));
    assert_eq!(calls.get(), 3);
}

#[test]
fn a_thread_without_any_logger_evaluates_nothing() {
    // G58
    // This thread has no scope and the program has no logger. Other
    // tests of this file have scopes alive, which opens the fast level;
    // the macros must still not evaluate anything here.
    let calls = std::cell::Cell::new(0u32);
    let bump = |value: u32| {
        calls.set(calls.get() + 1);
        value
    };
    for _ in 0..100 {
        xbase::error!("m", v = bump(1));
        xbase::trace!(target: "t", format_args!("{}", bump(1)));
    }
    assert_eq!(calls.get(), 0);
}

fn describe(n: u32) -> &'static str {
    // In the arms of a `match`, with and without braces.
    match n {
        0 => xbase::info!(target: "t", "zero"),
        1 => {
            xbase::info!(target: "t", "one", n = n);
        }
        2 => xbase::warn!("two", n = n,),
        _ => xbase::log!(xbase::log::Level::Error, "many", n = n),
    }
    if n == 0 { "zero" } else { "more" }
}

#[test]
fn the_macros_are_expressions_of_type_unit() {
    let (keep, _scope) = capture();

    // In expression position.
    let unit: () = xbase::info!(target: "t", "bound to a name");
    assert_eq!(unit, ());
    let units = [
        xbase::trace!(target: "t", "in"),
        xbase::debug!(target: "t", "an", n = 1),
        xbase::error!(target: "t", "array"),
    ];
    assert_eq!(units.len(), 3);
    let closure = |n: u8| xbase::info!(target: "t", "from a closure", n = n);
    closure(1);
    Some(2u8)
        .into_iter()
        .for_each(|n| xbase::info!(target: "t", "in for_each", n = n));
    let _: Option<()> = Some(3u8).map(|n| xbase::warn!(target: "t", "in map", n = n));
    assert_eq!(keep.lines().len(), 7);

    // In `if` and `else` without braces of their own, and as the last
    // expression of a block.
    let flag = keep.lines().len() == 7;
    if flag {
        xbase::info!(target: "t", "then")
    } else {
        xbase::info!(target: "t", "else")
    }
    assert_eq!(keep.last(), "INFO t then");
    let result: () = if !flag {
        xbase::info!(target: "t", "then")
    } else {
        xbase::error!(target: "t", "else", flag = flag)
    };
    assert_eq!(result, ());
    assert_eq!(keep.last(), "ERROR t else flag=true");

    // In `match` arms.
    assert_eq!(describe(0), "zero");
    assert_eq!(keep.last(), "INFO t zero");
    assert_eq!(describe(1), "more");
    assert_eq!(keep.last(), "INFO t one n=1");
    describe(2);
    assert_eq!(keep.last(), "WARN log_macros two n=2");
    describe(9);
    assert_eq!(keep.last(), "ERROR log_macros many n=9");

    // As a statement, in loops, and after `return`-like control flow.
    for n in 0..2 {
        xbase::info!(target: "t", "loop", n = n);
    }
    let mut n = 0;
    while n < 1 {
        xbase::info!(target: "t", "while", n = n);
        n += 1;
    }
    let value = {
        xbase::info!(target: "t", "inside a block");
        5
    };
    assert_eq!(value, 5);
    assert_eq!(keep.last(), "INFO t inside a block");
}

#[test]
fn the_macros_work_inside_other_macros_and_generic_code() {
    macro_rules! twice {
        ($($call:tt)*) => {{
            $($call)*;
            $($call)*;
        }};
    }
    macro_rules! with_key {
        ($key:ident, $value:expr) => {
            xbase::info!(target: "t", "from a macro", $key = $value)
        };
    }
    fn generic<T: xbase::log::ToValue, M: std::fmt::Display>(message: M, value: T) {
        xbase::info!(target: "t", message, value = value);
    }
    async fn in_async() {
        xbase::info!(target: "t", "in an async fn");
    }

    let (keep, _scope) = capture();
    twice!(xbase::info!(target: "t", "again", n = 1));
    assert_eq!(keep.lines(), ["INFO t again n=1", "INFO t again n=1"]);
    with_key!(port, 8080);
    assert_eq!(keep.last(), "INFO t from a macro port=8080");
    generic("generic", 1u8);
    assert_eq!(keep.last(), "INFO t generic value=1");
    generic(format_args!("{}", 2), Some("x"));
    assert_eq!(keep.last(), "INFO t 2 value='x'");
    // The future is only built, never run: this proves that it compiles.
    drop(in_async());

    // In a constant context nothing is logged, but a `fn` item inside a
    // `const` block can hold a call.
    const _: () = {
        #[allow(dead_code)]
        fn unused() {
            xbase::info!("never called");
        }
    };
}

#[test]
fn the_macros_can_be_imported_by_name() {
    mod importing {
        use xbase::{debug, error, info, log, trace, warn};

        pub fn all() {
            trace!(target: "t", "1");
            debug!(target: "t", "2");
            info!(target: "t", "3");
            warn!(target: "t", "4");
            error!(target: "t", "5");
            log!(target: "t", xbase::log::Level::Info, "6");
        }
    }
    let (keep, _scope) = capture();
    importing::all();
    assert_eq!(keep.lines().len(), 6);

    // `#[warn(..)]` and `#[allow(..)]` still mean the attributes when
    // the macros are in scope.
    mod with_attributes {
        #[allow(unused_imports)]
        use xbase::{error, warn};

        #[warn(dead_code)]
        #[allow(dead_code)]
        pub fn f() {}
    }
    with_attributes::f();
}
