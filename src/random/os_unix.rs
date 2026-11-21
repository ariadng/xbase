// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The random source on Unix: the random device of the kernel.
//!
//! This is the only file of the crate that opens a file, and it opens
//! two: `/dev/urandom` and, on Linux and Android, `/dev/random`.
//!
//! How one call works:
//!
//! 1. **Seeding gate (Linux and Android only).** Before the first use,
//!    `/dev/random` is opened, checked to be character device 1:8, and
//!    one byte is read from it. That read waits until the kernel
//!    generator has been seeded. Success is remembered in an atomic flag;
//!    until it succeeds, every call fails with `xbase.random.unavailable`.
//! 2. **The handle.** `/dev/urandom` is opened once and kept. A call
//!    takes the lock only to copy the shared pointer; no lock is held
//!    while the device is read. A poisoned lock is recovered: the state
//!    behind it is one `Option` and cannot be half-written.
//! 3. **The check, on every call.** `metadata()` on the open handle (an
//!    `fstat`, so no path is looked up again) must say "character
//!    device", and on Linux and Android also major 1, minor 9. A kept
//!    handle that fails is given up and the device is opened and checked
//!    once more; if that fails too the call fails with
//!    `xbase.random.not_a_device`.
//! 4. **The read.** The buffer is filled in a loop. A short read goes
//!    on, an interrupted read is retried (1 024 times in a row at most),
//!    end of file and every other failure is an error.
//! 5. **The second look.** After the read the handle is checked again. A
//!    descriptor that was closed and reused by other code between the
//!    check and the read is caught here: the bytes are thrown away and
//!    the call is done once more on a new handle.
//! 6. **On any failure the caller's buffer is all zero.**
//!
//! Nothing weaker is ever used, and no random byte is kept after a call.
//!
//! A kept handle that fails its check is not closed, it is leaked. Such a
//! handle failed because its descriptor number does not belong to this
//! file any more (other code closed it, and the number may have been
//! given to another file). Closing it would close that other file.

use crate::error::{Error, ErrorKind, Result, codes};
use crate::limits::RANDOM_MAX_INTERRUPTS;
use crate::util::internal;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

/// True where the device numbers are fixed by the kernel and are checked,
/// and where the seeding gate is needed: Linux and Android.
const NUMBERED: bool = cfg!(any(target_os = "linux", target_os = "android"));

/// The two devices this file may open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Device {
    /// `/dev/urandom`: where every random byte comes from.
    Urandom,
    /// `/dev/random`: read once, one byte, for the seeding gate.
    Random,
}

impl Device {
    /// The path of the device.
    const fn path(self) -> &'static str {
        match self {
            Device::Urandom => "/dev/urandom",
            Device::Random => "/dev/random",
        }
    }

    /// Major and minor number of the device on Linux and Android.
    const fn numbers(self) -> (u64, u64) {
        match self {
            Device::Urandom => (1, 9),
            Device::Random => (1, 8),
        }
    }
}

/// What `fstat` said about an open handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stat {
    /// The handle is a character device.
    char_device: bool,
    /// The device number (`st_rdev`), as the system encodes it.
    rdev: u64,
}

/// The major number in a Linux `dev_t`.
///
/// The layout is the one of glibc, musl and bionic: the major number is
/// bits 8 to 19 and bits 32 to 51, the minor number is bits 0 to 7 and
/// bits 12 to 31. This is right for small numbers (`0x109` is 1:9) and
/// for numbers that need the high parts.
const fn major(rdev: u64) -> u64 {
    ((rdev >> 32) & 0xffff_f000) | ((rdev >> 8) & 0x0000_0fff)
}

/// The minor number in a Linux `dev_t`. See [`major`].
const fn minor(rdev: u64) -> u64 {
    ((rdev >> 12) & 0xffff_ff00) | (rdev & 0x0000_00ff)
}

/// The one check of this file: is this open handle the wanted device?
///
/// `numbered` is [`NUMBERED`] in every call outside the tests.
fn is_expected(stat: Stat, device: Device, numbered: bool) -> bool {
    if !stat.char_device {
        return false;
    }
    if !numbered {
        return true;
    }
    (major(stat.rdev), minor(stat.rdev)) == device.numbers()
}

/// An open device, as far as this file needs one. `File` is the real
/// one; the tests have others.
trait Handle {
    /// `fstat` on the open handle.
    fn stat(&self) -> io::Result<Stat>;
    /// One `read`. It may give fewer bytes than asked for.
    fn read_some(&self, buf: &mut [u8]) -> io::Result<usize>;
}

impl Handle for File {
    fn stat(&self) -> io::Result<Stat> {
        let metadata = self.metadata()?;
        Ok(Stat {
            char_device: metadata.file_type().is_char_device(),
            rdev: metadata.rdev(),
        })
    }

    fn read_some(&self, buf: &mut [u8]) -> io::Result<usize> {
        let mut file: &File = self;
        file.read(buf)
    }
}

/// Opens a device. The real one opens a path; the tests have others.
trait Opener {
    /// What an open device is.
    type Handle: Handle;
    /// Opens the device for reading.
    fn open(&self, device: Device) -> io::Result<Self::Handle>;
}

/// The real opener: two paths in the file system.
struct DeviceFiles {
    urandom: &'static str,
    random: &'static str,
}

impl Opener for DeviceFiles {
    type Handle = File;

    fn open(&self, device: Device) -> io::Result<File> {
        File::open(match device {
            Device::Urandom => self.urandom,
            Device::Random => self.random,
        })
    }
}

/// An error of this file: kind `Unavailable`, and which device it is
/// about.
fn failure(code: &'static str, message: &'static str, device: Device) -> Error {
    Error::new(ErrorKind::Unavailable, code, message).with_attr("device", device.path())
}

/// The error for a device that cannot be opened.
fn cannot_open(device: Device, cause: io::Error) -> Error {
    let message = match device {
        Device::Urandom => "the random device /dev/urandom cannot be opened",
        Device::Random => "the seeding device /dev/random cannot be opened",
    };
    failure(codes::RANDOM_UNAVAILABLE, message, device).with_source(cause)
}

/// The error for an open handle that is not the wanted device.
fn not_a_device(device: Device) -> Error {
    let message = match device {
        Device::Urandom => "the file opened as /dev/urandom is not the random device",
        Device::Random => "the file opened as /dev/random is not the seeding device",
    };
    failure(codes::RANDOM_NOT_A_DEVICE, message, device)
}

/// The error for a read that failed.
fn read_failed(message: &'static str) -> Error {
    Error::new(ErrorKind::Unavailable, codes::RANDOM_READ_FAILED, message)
}

/// Checks an open handle. `Err(xbase.random.not_a_device)` when it is
/// not the wanted device, or when it cannot be looked at.
fn verify<H: Handle>(handle: &H, device: Device) -> Result<()> {
    match handle.stat() {
        Ok(stat) if is_expected(stat, device, NUMBERED) => Ok(()),
        Ok(stat) => {
            let error = not_a_device(device).with_attr("char_device", stat.char_device);
            if NUMBERED {
                Err(error
                    .with_attr("major", major(stat.rdev))
                    .with_attr("minor", minor(stat.rdev)))
            } else {
                Err(error)
            }
        }
        Err(cause) => Err(not_a_device(device).with_source(cause)),
    }
}

/// Opens a device and checks it. A handle that fails the check is closed.
fn open_verified<O: Opener>(opener: &O, device: Device) -> Result<O::Handle> {
    let handle = match opener.open(device) {
        Ok(handle) => handle,
        Err(cause) => return Err(cannot_open(device, cause)),
    };
    verify(&handle, device)?;
    Ok(handle)
}

/// Fills the whole buffer from the handle, or fails.
///
/// The buffer is not zeroed here on failure; [`Source::fill`] does that
/// for every failure in one place.
fn read_full<H: Handle>(handle: &H, buf: &mut [u8]) -> Result<()> {
    let mut rest = buf;
    let mut interrupts: usize = 0;
    while !rest.is_empty() {
        match handle.read_some(rest) {
            Ok(0) => return Err(read_failed("the random device returned end of file")),
            Ok(count) => {
                rest = match std::mem::take(&mut rest).get_mut(count..) {
                    Some(rest) => rest,
                    None => return Err(internal("a read returned more bytes than asked for")),
                };
                interrupts = 0;
            }
            Err(cause) if cause.kind() == io::ErrorKind::Interrupted => {
                if interrupts >= RANDOM_MAX_INTERRUPTS {
                    return Err(read_failed(
                        "reading the random device was interrupted too many times in a row",
                    )
                    .with_source(cause));
                }
                interrupts = interrupts.saturating_add(1);
            }
            Err(cause) => {
                return Err(read_failed("reading the random device failed").with_source(cause));
            }
        }
    }
    Ok(())
}

/// The state of the random source: the kept handle and the gate flag.
///
/// There is one for the whole program, [`SOURCE`]. The tests make their
/// own, with other openers.
struct Source<O: Opener> {
    opener: O,
    /// The kept handle to `/dev/urandom`. `None` until the first use and
    /// after a handle was given up.
    handle: RwLock<Option<Arc<O::Handle>>>,
    /// Set once the seeding gate has passed. Never cleared.
    seeded: AtomicBool,
}

impl<O: Opener> Source<O> {
    const fn new(opener: O) -> Source<O> {
        Source {
            opener,
            handle: RwLock::new(None),
            seeded: AtomicBool::new(false),
        }
    }

    /// Fills the buffer with random bytes. On failure the buffer is all
    /// zero. An empty buffer still runs the gate and the check.
    fn fill(&self, buf: &mut [u8]) -> Result<()> {
        let result = self.try_fill(buf);
        if result.is_err() {
            buf.fill(0);
        }
        result
    }

    fn try_fill(&self, buf: &mut [u8]) -> Result<()> {
        if NUMBERED {
            self.seed_gate()?;
        }
        let handle = self.checked_handle()?;
        read_full(&*handle, buf)?;
        if verify(&*handle, Device::Urandom).is_ok() {
            return Ok(());
        }
        // The handle was good before the read and is not good after it:
        // its descriptor changed under the read. Whatever was read is
        // not trusted. One more try, on a new handle.
        self.give_up(&handle);
        buf.fill(0);
        let handle = self.open_and_keep()?;
        read_full(&*handle, buf)?;
        verify(&*handle, Device::Urandom)
    }

    /// The seeding gate. See the top of the file.
    fn seed_gate(&self) -> Result<()> {
        if self.seeded.load(Ordering::Acquire) {
            return Ok(());
        }
        // Two threads may both get here on the first use. Each then
        // reads its own byte, which is harmless; no lock is needed.
        self.wait_for_seed()?;
        self.seeded.store(true, Ordering::Release);
        Ok(())
    }

    /// Opens `/dev/random`, checks it, reads one byte and closes it.
    /// Every failure is `xbase.random.unavailable`.
    fn wait_for_seed(&self) -> Result<()> {
        let device = Device::Random;
        let handle = match self.opener.open(device) {
            Ok(handle) => handle,
            Err(cause) => return Err(cannot_open(device, cause)),
        };
        if let Err(cause) = verify(&handle, device) {
            let message = "the seeding device /dev/random is not the right device";
            return Err(failure(codes::RANDOM_UNAVAILABLE, message, device).with_source(cause));
        }
        let mut byte = [0u8; 1];
        let read = read_full(&handle, &mut byte);
        byte.fill(0);
        match read {
            Ok(()) => Ok(()),
            Err(cause) => {
                let message = "the seeding device /dev/random cannot be read";
                Err(failure(codes::RANDOM_UNAVAILABLE, message, device).with_source(cause))
            }
        }
    }

    /// A handle to `/dev/urandom` that passed the check just before.
    fn checked_handle(&self) -> Result<Arc<O::Handle>> {
        if let Some(handle) = self.kept() {
            if verify(&*handle, Device::Urandom).is_ok() {
                return Ok(handle);
            }
            self.give_up(&handle);
        }
        self.open_and_keep()
    }

    /// The kept handle, if there is one.
    fn kept(&self) -> Option<Arc<O::Handle>> {
        let slot = self.handle.read().unwrap_or_else(PoisonError::into_inner);
        slot.clone()
    }

    /// Opens `/dev/urandom`, checks it and keeps it for later calls.
    fn open_and_keep(&self) -> Result<Arc<O::Handle>> {
        let handle = Arc::new(open_verified(&self.opener, Device::Urandom)?);
        let mut slot = self.handle.write().unwrap_or_else(PoisonError::into_inner);
        // A handle that another thread put there in the meantime stays.
        // Only `give_up` takes a handle out, so that a handle whose
        // descriptor is not ours any more is never closed by accident.
        if slot.is_none() {
            *slot = Some(Arc::clone(&handle));
        }
        Ok(handle)
    }

    /// Takes a kept handle that failed its check out of the slot, and
    /// leaks it instead of closing it (see the top of the file).
    fn give_up(&self, failed: &Arc<O::Handle>) {
        let mut slot = self.handle.write().unwrap_or_else(PoisonError::into_inner);
        let is_kept = match slot.as_ref() {
            Some(kept) => Arc::ptr_eq(kept, failed),
            None => false,
        };
        if is_kept {
            if let Some(kept) = slot.take() {
                std::mem::forget(kept);
            }
        }
    }
}

/// The random source of the program.
static SOURCE: Source<DeviceFiles> = Source::new(DeviceFiles {
    urandom: "/dev/urandom",
    random: "/dev/random",
});

/// Fills the buffer from the kernel. On failure the buffer is all zero.
///
/// An empty buffer reads nothing, but the source is still opened and
/// checked: `Ok` always means "the random source is there and is the
/// right device".
pub(crate) fn fill(buf: &mut [u8]) -> Result<()> {
    SOURCE.fill(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Attr;
    use std::collections::VecDeque;
    use std::error::Error as _;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    const URANDOM: Stat = Stat {
        char_device: true,
        rdev: 0x109,
    };
    const RANDOM: Stat = Stat {
        char_device: true,
        rdev: 0x108,
    };
    const NULL: Stat = Stat {
        char_device: true,
        rdev: 0x103,
    };
    const REGULAR: Stat = Stat {
        char_device: false,
        rdev: 0,
    };
    const A_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    const A_DIRECTORY: &str = env!("CARGO_MANIFEST_DIR");
    const NO_SUCH_FILE: &str = "/xbase-test/no-such-device";

    /// One step of a scripted read.
    #[derive(Debug, Clone, Copy)]
    enum Step {
        /// Give at most this many bytes.
        Bytes(usize),
        Interrupted,
        EndOfFile,
        Fail,
        /// Claim more bytes than the buffer has.
        TooMany,
    }

    /// A handle that follows a script. When the script is over, every
    /// read fills the whole buffer. Every byte it gives is `0xAB`.
    struct Fake {
        /// What `stat` says, call by call; the last entry stays. `None`
        /// is a `stat` that fails.
        stats: Mutex<VecDeque<Option<Stat>>>,
        script: Mutex<VecDeque<Step>>,
        /// When set, every read is interrupted.
        always_interrupted: bool,
        reads: AtomicUsize,
    }

    impl Fake {
        fn new(stat: Stat) -> Fake {
            Fake {
                stats: Mutex::new(VecDeque::from([Some(stat)])),
                script: Mutex::new(VecDeque::new()),
                always_interrupted: false,
                reads: AtomicUsize::new(0),
            }
        }

        fn stats(self, stats: &[Option<Stat>]) -> Fake {
            *self.stats.lock().unwrap() = stats.iter().copied().collect();
            self
        }

        fn script(self, steps: &[Step]) -> Fake {
            *self.script.lock().unwrap() = steps.iter().copied().collect();
            self
        }

        fn reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }
    }

    impl Handle for Fake {
        fn stat(&self) -> io::Result<Stat> {
            let mut stats = self.stats.lock().unwrap();
            let stat = if stats.len() > 1 {
                stats.pop_front().unwrap()
            } else {
                *stats.front().unwrap()
            };
            stat.ok_or_else(|| io::Error::other("bad descriptor"))
        }

        fn read_some(&self, buf: &mut [u8]) -> io::Result<usize> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            if self.always_interrupted {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            let step = self.script.lock().unwrap().pop_front();
            let count = match step {
                None => buf.len(),
                Some(Step::Bytes(most)) => most.min(buf.len()),
                Some(Step::Interrupted) => return Err(io::Error::from(io::ErrorKind::Interrupted)),
                Some(Step::EndOfFile) => return Ok(0),
                Some(Step::Fail) => return Err(io::Error::other("the device broke")),
                Some(Step::TooMany) => return Ok(buf.len() + 1),
            };
            buf[..count].fill(0xAB);
            Ok(count)
        }
    }

    type Maker = Box<dyn Fn(usize) -> io::Result<Fake> + Send + Sync>;

    /// An opener that makes scripted handles and counts the opens. Each
    /// maker gets the number of the open, from 0.
    struct FakeOpener {
        urandom: Maker,
        random: Maker,
        urandom_opens: AtomicUsize,
        random_opens: AtomicUsize,
    }

    impl FakeOpener {
        fn new(urandom: Maker) -> FakeOpener {
            FakeOpener {
                urandom,
                random: Box::new(|_| Ok(Fake::new(RANDOM))),
                urandom_opens: AtomicUsize::new(0),
                random_opens: AtomicUsize::new(0),
            }
        }

        fn good() -> FakeOpener {
            FakeOpener::new(Box::new(|_| Ok(Fake::new(URANDOM))))
        }

        fn random(mut self, random: Maker) -> FakeOpener {
            self.random = random;
            self
        }
    }

    impl Opener for FakeOpener {
        type Handle = Fake;

        fn open(&self, device: Device) -> io::Result<Fake> {
            match device {
                Device::Urandom => {
                    (self.urandom)(self.urandom_opens.fetch_add(1, Ordering::SeqCst))
                }
                Device::Random => (self.random)(self.random_opens.fetch_add(1, Ordering::SeqCst)),
            }
        }
    }

    impl Source<FakeOpener> {
        fn urandom_opens(&self) -> usize {
            self.opener.urandom_opens.load(Ordering::SeqCst)
        }

        fn random_opens(&self) -> usize {
            self.opener.random_opens.load(Ordering::SeqCst)
        }
    }

    /// A source whose first `/dev/urandom` handle follows the script and
    /// whose later ones are plain good handles.
    fn scripted(steps: &'static [Step]) -> Source<FakeOpener> {
        Source::new(FakeOpener::new(Box::new(move |open| {
            let fake = Fake::new(URANDOM);
            Ok(if open == 0 { fake.script(steps) } else { fake })
        })))
    }

    /// A source whose first `/dev/urandom` handle gives these answers to
    /// `stat`, and whose later ones give those.
    fn with_stats(
        first: &'static [Option<Stat>],
        later: &'static [Option<Stat>],
    ) -> Source<FakeOpener> {
        Source::new(FakeOpener::new(Box::new(move |open| {
            Ok(Fake::new(URANDOM).stats(if open == 0 { first } else { later }))
        })))
    }

    /// A real opener with other paths.
    fn files(urandom: &'static str, random: &'static str) -> Source<DeviceFiles> {
        Source::new(DeviceFiles { urandom, random })
    }

    fn stat_of(path: &str) -> Stat {
        File::open(path).unwrap().stat().unwrap()
    }

    /// Fills a buffer of marker bytes and requires an error with this
    /// code and an all-zero buffer.
    fn must_fail<O: Opener>(source: &Source<O>, len: usize, code: &str) -> Error {
        let mut buf = vec![0x55u8; len];
        let error = source.fill(&mut buf).unwrap_err();
        assert_eq!(error.code(), code, "{error:?}");
        assert_eq!(error.kind(), ErrorKind::Unavailable);
        assert!(buf.iter().all(|&b| b == 0), "the buffer was not zeroed");
        error
    }

    // ----- the device numbers -----

    #[test]
    fn device_numbers_are_decoded() {
        assert_eq!((major(0x109), minor(0x109)), (1, 9));
        assert_eq!((major(0x108), minor(0x108)), (1, 8));
        assert_eq!((major(0x103), minor(0x103)), (1, 3));
        assert_eq!((major(0), minor(0)), (0, 0));
        // The largest numbers: 32 bits each.
        assert_eq!(major(u64::MAX), 0xffff_ffff);
        assert_eq!(minor(u64::MAX), 0xffff_ffff);
        // Each part alone, built the way glibc's `makedev` builds it.
        let makedev = |major: u64, minor: u64| {
            ((major & 0xffff_f000) << 32)
                | ((major & 0x0000_0fff) << 8)
                | ((minor & 0xffff_ff00) << 12)
                | (minor & 0x0000_00ff)
        };
        for (a, b) in [
            (1, 9),
            (0, 255),
            (0, 256),
            (4095, 0),
            (4096, 0),
            (0xffff_ffff, 0),
            (0, 0xffff_ffff),
            (0x1234_5678, 0x9abc_def0),
        ] {
            let dev = makedev(a, b);
            assert_eq!((major(dev), minor(dev)), (a, b), "{a}:{b}");
        }
    }

    #[test]
    fn large_device_numbers_do_not_pass_as_small_ones() {
        // A minor number of 265 has the low byte 9 but is not 9. Neither
        // is anything that differs only in the high parts.
        let high_minor = Stat {
            char_device: true,
            rdev: 0x10_0109,
        };
        assert_eq!((major(high_minor.rdev), minor(high_minor.rdev)), (1, 265));
        assert!(!is_expected(high_minor, Device::Urandom, true));
        let high_major = Stat {
            char_device: true,
            rdev: 0x0000_1000_0000_0109,
        };
        assert_eq!(major(high_major.rdev), 4097);
        assert!(!is_expected(high_major, Device::Urandom, true));
        // Exactly one `rdev` value is 1:9: every single changed bit is
        // refused.
        for bit in 0..64 {
            let stat = Stat {
                char_device: true,
                rdev: 0x109 ^ (1 << bit),
            };
            assert!(!is_expected(stat, Device::Urandom, true), "bit {bit}");
        }
    }

    #[test]
    fn the_check_function() {
        assert!(is_expected(URANDOM, Device::Urandom, true));
        assert!(is_expected(RANDOM, Device::Random, true));
        assert!(!is_expected(RANDOM, Device::Urandom, true));
        assert!(!is_expected(URANDOM, Device::Random, true));
        assert!(!is_expected(NULL, Device::Urandom, true));
        assert!(!is_expected(REGULAR, Device::Urandom, true));
        // The right numbers on something that is not a character device
        // (a block device, say) are refused.
        let block = Stat {
            char_device: false,
            rdev: 0x109,
        };
        assert!(!is_expected(block, Device::Urandom, true));
        assert!(!is_expected(block, Device::Urandom, false));
        // Without numbers (macOS, BSD): any character device passes.
        assert!(is_expected(URANDOM, Device::Urandom, false));
        assert!(is_expected(NULL, Device::Urandom, false));
        assert!(!is_expected(REGULAR, Device::Urandom, false));
    }

    #[test]
    fn the_check_function_on_real_files() {
        // R17
        // Also threat 2 of the proposal.
        let regular = stat_of(A_FILE);
        assert!(!regular.char_device);
        assert!(!is_expected(regular, Device::Urandom, NUMBERED));
        assert!(!is_expected(regular, Device::Urandom, false));
        assert!(!is_expected(regular, Device::Random, NUMBERED));

        let directory = stat_of(A_DIRECTORY);
        assert!(!is_expected(directory, Device::Urandom, NUMBERED));
        assert!(!is_expected(directory, Device::Urandom, false));

        let null = stat_of("/dev/null");
        assert!(null.char_device);
        if NUMBERED {
            assert_eq!((major(null.rdev), minor(null.rdev)), (1, 3));
            assert!(!is_expected(null, Device::Urandom, NUMBERED));
            assert!(!is_expected(null, Device::Random, NUMBERED));
        }

        let urandom = stat_of("/dev/urandom");
        assert!(is_expected(urandom, Device::Urandom, NUMBERED));
        let random = stat_of("/dev/random");
        assert!(is_expected(random, Device::Random, NUMBERED));
        if NUMBERED {
            assert_eq!(urandom.rdev, 0x109);
            assert_eq!(random.rdev, 0x108);
            // `/dev/random` is accepted only for the seeding gate, and
            // `/dev/urandom` only for reading.
            assert!(!is_expected(random, Device::Urandom, NUMBERED));
            assert!(!is_expected(urandom, Device::Random, NUMBERED));
        }
    }

    #[test]
    fn verify_refuses_wrong_files() {
        // R17
        for path in [A_FILE, A_DIRECTORY] {
            let file = File::open(path).unwrap();
            let error = verify(&file, Device::Urandom).unwrap_err();
            assert_eq!(error.code(), "xbase.random.not_a_device");
            assert_eq!(error.attr("char_device"), Some(&Attr::from(false)));
        }
        verify(&File::open("/dev/urandom").unwrap(), Device::Urandom).unwrap();
        verify(&File::open("/dev/random").unwrap(), Device::Random).unwrap();
        if NUMBERED {
            let null = File::open("/dev/null").unwrap();
            let error = verify(&null, Device::Urandom).unwrap_err();
            assert_eq!(error.code(), "xbase.random.not_a_device");
            assert_eq!(error.attr("major"), Some(&Attr::from(1u64)));
            assert_eq!(error.attr("minor"), Some(&Attr::from(3u64)));
            let random = File::open("/dev/random").unwrap();
            assert!(verify(&random, Device::Urandom).is_err());
        }
    }

    #[test]
    fn a_handle_that_cannot_be_looked_at_is_refused() {
        let fake = Fake::new(URANDOM).stats(&[None]);
        let error = verify(&fake, Device::Urandom).unwrap_err();
        assert_eq!(error.code(), "xbase.random.not_a_device");
        assert_eq!(error.source().unwrap().to_string(), "bad descriptor");
    }

    // ----- the real devices -----

    #[test]
    fn the_real_source_works() {
        let mut a = [0u8; 64];
        let mut b = [0u8; 64];
        fill(&mut a).unwrap();
        fill(&mut b).unwrap();
        assert_ne!(a, b);
        assert_ne!(a, [0u8; 64]);
        if NUMBERED {
            assert!(SOURCE.seeded.load(Ordering::SeqCst));
        }
        assert!(SOURCE.kept().is_some());
    }

    #[test]
    fn an_empty_buffer_still_checks_the_source() {
        // R1
        // The ruling for this package: `Ok` must not depend on the
        // length. An empty buffer reads nothing, but opens and checks.
        fill(&mut []).unwrap();
        let good = Source::new(FakeOpener::good());
        good.fill(&mut []).unwrap();
        assert_eq!(good.urandom_opens(), 1);
        assert_eq!(good.kept().unwrap().reads(), 0);

        let missing = files(NO_SUCH_FILE, "/dev/random");
        must_fail(&missing, 0, "xbase.random.unavailable");
        let wrong = files(A_FILE, "/dev/random");
        must_fail(&wrong, 0, "xbase.random.not_a_device");
    }

    #[test]
    fn a_missing_device_is_unavailable() {
        // R18
        let source = files(NO_SUCH_FILE, "/dev/random");
        let error = must_fail(&source, 32, "xbase.random.unavailable");
        let cause = error.find_source::<io::Error>().unwrap();
        assert_eq!(cause.kind(), io::ErrorKind::NotFound);
        assert_eq!(error.attr("device"), Some(&Attr::from("/dev/urandom")));
        assert!(source.kept().is_none());
        // The next call tries again; nothing was remembered.
        must_fail(&source, 32, "xbase.random.unavailable");
    }

    #[test]
    fn wrong_files_in_place_of_the_device_are_refused() {
        // R17
        // Threat 2: a regular file, a directory and another device where
        // `/dev/urandom` should be. No byte of them is handed out.
        let mut paths = vec![A_FILE, A_DIRECTORY];
        if NUMBERED {
            paths.push("/dev/null");
            paths.push("/dev/zero");
            paths.push("/dev/random");
        }
        for path in paths {
            let source = files(path, "/dev/random");
            must_fail(&source, 32, "xbase.random.not_a_device");
            assert!(source.kept().is_none(), "{path} was kept");
        }
    }

    #[test]
    fn the_seeding_gate_fails_closed() {
        if !NUMBERED {
            // No gate on this system.
            return;
        }
        // A missing `/dev/random`: no bytes, although `/dev/urandom` is
        // there and fine.
        let source = files("/dev/urandom", NO_SUCH_FILE);
        let error = must_fail(&source, 32, "xbase.random.unavailable");
        let cause = error.find_source::<io::Error>().unwrap();
        assert_eq!(cause.kind(), io::ErrorKind::NotFound);
        assert_eq!(error.attr("device"), Some(&Attr::from("/dev/random")));
        assert!(!source.seeded.load(Ordering::SeqCst));
        assert!(source.kept().is_none(), "opened before the gate");

        // A wrong file in its place, `/dev/urandom` itself included.
        for path in [A_FILE, A_DIRECTORY, "/dev/null", "/dev/urandom"] {
            let source = files("/dev/urandom", path);
            let error = must_fail(&source, 32, "xbase.random.unavailable");
            let cause = error.find_source::<Error>().unwrap();
            assert_eq!(cause.code(), "xbase.random.not_a_device");
            assert!(!source.seeded.load(Ordering::SeqCst));
            assert!(source.kept().is_none(), "opened before the gate");
        }

        // A seeding device that cannot be read.
        for step in [Step::EndOfFile, Step::Fail] {
            let source = Source::new(
                FakeOpener::good().random(Box::new(move |_| Ok(Fake::new(RANDOM).script(&[step])))),
            );
            let error = must_fail(&source, 32, "xbase.random.unavailable");
            let cause = error.find_source::<Error>().unwrap();
            assert_eq!(cause.code(), "xbase.random.read_failed");
            assert_eq!(source.urandom_opens(), 0);
        }
    }

    #[test]
    fn a_failed_gate_is_tried_again_and_a_passed_gate_is_not() {
        if !NUMBERED {
            // No gate on this system.
            return;
        }
        // The first two opens of the seeding device fail.
        let source = Source::new(FakeOpener::good().random(Box::new(|open| {
            if open < 2 {
                Err(io::Error::from(io::ErrorKind::NotFound))
            } else {
                Ok(Fake::new(RANDOM))
            }
        })));
        must_fail(&source, 8, "xbase.random.unavailable");
        must_fail(&source, 8, "xbase.random.unavailable");
        let mut buf = [0u8; 8];
        source.fill(&mut buf).unwrap();
        assert_eq!(buf, [0xAB; 8]);
        source.fill(&mut buf).unwrap();
        source.fill(&mut buf).unwrap();
        assert_eq!(source.random_opens(), 3);
        assert_eq!(source.urandom_opens(), 1);
    }

    #[test]
    fn ready_twice_runs_the_gate_once() {
        // R25
        // Counted on an opener that opens the real devices.
        struct Counting {
            files: DeviceFiles,
            urandom: AtomicUsize,
            random: AtomicUsize,
        }
        impl Opener for Counting {
            type Handle = File;
            fn open(&self, device: Device) -> io::Result<File> {
                match device {
                    Device::Urandom => self.urandom.fetch_add(1, Ordering::SeqCst),
                    Device::Random => self.random.fetch_add(1, Ordering::SeqCst),
                };
                self.files.open(device)
            }
        }
        let source = Source::new(Counting {
            files: DeviceFiles {
                urandom: "/dev/urandom",
                random: "/dev/random",
            },
            urandom: AtomicUsize::new(0),
            random: AtomicUsize::new(0),
        });
        // `ready()` is a fill of nothing.
        source.fill(&mut []).unwrap();
        source.fill(&mut []).unwrap();
        let mut buf = [0u8; 32];
        source.fill(&mut buf).unwrap();
        assert_ne!(buf, [0u8; 32]);
        assert_eq!(source.opener.urandom.load(Ordering::SeqCst), 1);
        let gate_runs = source.opener.random.load(Ordering::SeqCst);
        assert_eq!(gate_runs, usize::from(NUMBERED));
        assert_eq!(source.seeded.load(Ordering::SeqCst), NUMBERED);
    }

    // ----- the read loop -----

    #[test]
    fn end_of_file_is_an_error() {
        // R19
        let source = scripted(&[Step::EndOfFile]);
        let error = must_fail(&source, 32, "xbase.random.read_failed");
        assert!(error.message().contains("end of file"));
        // After some bytes, too.
        let source = scripted(&[Step::Bytes(10), Step::EndOfFile]);
        must_fail(&source, 32, "xbase.random.read_failed");
    }

    #[test]
    fn interrupted_reads_are_retried() {
        // R20
        let source = scripted(&[Step::Interrupted; 5]);
        let mut buf = [0u8; 32];
        source.fill(&mut buf).unwrap();
        assert_eq!(buf, [0xAB; 32]);
        assert_eq!(source.kept().unwrap().reads(), 6);
    }

    #[test]
    fn interrupted_forever_is_an_error() {
        // R20
        let source = Source::new(FakeOpener::new(Box::new(|_| {
            let mut fake = Fake::new(URANDOM);
            fake.always_interrupted = true;
            Ok(fake)
        })));
        let error = must_fail(&source, 32, "xbase.random.read_failed");
        let cause = error.find_source::<io::Error>().unwrap();
        assert_eq!(cause.kind(), io::ErrorKind::Interrupted);
        // 1 024 retries: the first read and 1 024 more.
        assert_eq!(RANDOM_MAX_INTERRUPTS, 1_024);
        assert_eq!(source.kept().unwrap().reads(), 1_025);
    }

    #[test]
    fn the_interrupt_count_is_for_reads_in_a_row() {
        // 1 024 interrupts, one byte, 1 024 interrupts, the rest: fine.
        let mut steps = vec![Step::Interrupted; 1_024];
        steps.push(Step::Bytes(1));
        steps.extend(vec![Step::Interrupted; 1_024]);
        let fake = Fake::new(URANDOM).script(&steps);
        let mut buf = [0u8; 16];
        read_full(&fake, &mut buf).unwrap();
        assert_eq!(buf, [0xAB; 16]);
        assert_eq!(fake.reads(), 2_050);

        // 1 025 in a row: an error.
        let fake = Fake::new(URANDOM).script(&vec![Step::Interrupted; 1_025]);
        let error = read_full(&fake, &mut buf).unwrap_err();
        assert_eq!(error.code(), "xbase.random.read_failed");
        assert_eq!(fake.reads(), 1_025);
    }

    #[test]
    fn one_byte_per_read_fills_the_buffer() {
        // R21
        let source = scripted(&[Step::Bytes(1); 300]);
        let mut buf = [0u8; 300];
        source.fill(&mut buf).unwrap();
        assert_eq!(buf, [0xAB; 300]);
        assert_eq!(source.kept().unwrap().reads(), 300);

        // Uneven short reads.
        let source = scripted(&[Step::Bytes(7), Step::Bytes(1), Step::Bytes(100)]);
        let mut buf = [0u8; 257];
        source.fill(&mut buf).unwrap();
        assert_eq!(buf, [0xAB; 257]);
        assert_eq!(source.kept().unwrap().reads(), 4);
    }

    #[test]
    fn a_failure_after_half_the_buffer_zeroes_all_of_it() {
        // R22
        let source = scripted(&[Step::Bytes(16), Step::Fail]);
        let error = must_fail(&source, 32, "xbase.random.read_failed");
        let cause = error.find_source::<io::Error>().unwrap();
        assert_eq!(cause.to_string(), "the device broke");
        // The handle is still the right device, so it is kept, and the
        // next call works.
        let mut buf = [0u8; 32];
        source.fill(&mut buf).unwrap();
        assert_eq!(buf, [0xAB; 32]);
        assert_eq!(source.urandom_opens(), 1);
    }

    #[test]
    fn a_read_that_claims_too_much_is_an_error() {
        let source = scripted(&[Step::TooMany]);
        let mut buf = [0x55u8; 32];
        let error = source.fill(&mut buf).unwrap_err();
        assert_eq!(error.code(), "xbase.internal");
        assert_eq!(buf, [0u8; 32]);
    }

    #[test]
    fn read_full_of_nothing_reads_nothing() {
        let fake = Fake::new(URANDOM);
        read_full(&fake, &mut []).unwrap();
        assert_eq!(fake.reads(), 0);
    }

    // ----- the kept handle -----

    #[test]
    fn a_kept_handle_that_fails_its_check_is_replaced() {
        // R23
        // Threat 3. The first handle passes when it is opened and after
        // its first read, and then turns into `/dev/null` (as a reused
        // descriptor would).
        let source = with_stats(
            &[Some(URANDOM), Some(URANDOM), Some(NULL)],
            &[Some(URANDOM)],
        );
        let mut buf = [0u8; 16];
        source.fill(&mut buf).unwrap();
        assert_eq!(source.urandom_opens(), 1);
        let first = source.kept().unwrap();

        let mut buf = [0u8; 16];
        source.fill(&mut buf).unwrap();
        assert_eq!(buf, [0xAB; 16]);
        assert_eq!(source.urandom_opens(), 2);
        let second = source.kept().unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        // Not one byte was read from the failed handle in that call.
        assert_eq!(first.reads(), 1);
        assert_eq!(second.reads(), 1);
        // The failed handle was leaked, not closed: one count is held by
        // `first` here and one was forgotten.
        assert_eq!(Arc::strong_count(&first), 2);
    }

    #[test]
    fn a_kept_handle_that_cannot_be_looked_at_is_replaced() {
        // R23
        let source = with_stats(&[Some(URANDOM), Some(URANDOM), None], &[Some(URANDOM)]);
        let mut buf = [0u8; 16];
        source.fill(&mut buf).unwrap();
        source.fill(&mut buf).unwrap();
        assert_eq!(buf, [0xAB; 16]);
        assert_eq!(source.urandom_opens(), 2);
    }

    #[test]
    fn a_reopen_that_fails_the_check_too_is_an_error() {
        // R23
        let source = with_stats(
            &[Some(URANDOM), Some(URANDOM), Some(NULL)],
            &[Some(REGULAR)],
        );
        let mut buf = [0u8; 16];
        source.fill(&mut buf).unwrap();
        must_fail(&source, 16, "xbase.random.not_a_device");
        assert_eq!(source.urandom_opens(), 2);
        assert!(source.kept().is_none());
        // Opened once more per call, never in a loop.
        must_fail(&source, 16, "xbase.random.not_a_device");
        assert_eq!(source.urandom_opens(), 3);
    }

    #[test]
    fn a_reopen_that_cannot_open_is_unavailable() {
        let source = Source::new(FakeOpener::new(Box::new(|open| {
            if open == 0 {
                Ok(Fake::new(URANDOM).stats(&[Some(URANDOM), Some(URANDOM), Some(NULL)]))
            } else {
                Err(io::Error::from(io::ErrorKind::NotFound))
            }
        })));
        let mut buf = [0u8; 16];
        source.fill(&mut buf).unwrap();
        must_fail(&source, 16, "xbase.random.unavailable");
        assert!(source.kept().is_none());
    }

    #[test]
    fn a_handle_that_changes_during_the_read_is_caught() {
        // Good at the check before the read, `/dev/null` after it: the
        // bytes of that read are thrown away and a new handle is read.
        let source = with_stats(&[Some(URANDOM), Some(NULL)], &[Some(URANDOM)]);
        let mut buf = [0u8; 16];
        source.fill(&mut buf).unwrap();
        assert_eq!(buf, [0xAB; 16]);
        assert_eq!(source.urandom_opens(), 2);
        assert_eq!(source.kept().unwrap().reads(), 1);

        // And when the new handle goes bad during its read as well: an
        // error and zeros, not a third try.
        let source = with_stats(&[Some(URANDOM), Some(NULL)], &[Some(URANDOM), Some(NULL)]);
        must_fail(&source, 16, "xbase.random.not_a_device");
        assert_eq!(source.urandom_opens(), 2);
    }

    #[test]
    fn an_injected_handle_to_dev_null_is_replaced() {
        // R23
        // Threat 3 with real files: the kept handle is swapped for one
        // to `/dev/null`, as if its descriptor number had been reused.
        let source = files("/dev/urandom", "/dev/random");
        let mut buf = [0u8; 64];
        source.fill(&mut buf).unwrap();
        let null = Arc::new(File::open("/dev/null").unwrap());
        *source.handle.write().unwrap() = Some(Arc::clone(&null));

        let mut buf = [0u8; 64];
        source.fill(&mut buf).unwrap();
        if NUMBERED {
            // `/dev/null` would have given end of file.
            assert_ne!(buf, [0u8; 64]);
            let kept = source.kept().unwrap();
            assert!(!Arc::ptr_eq(&kept, &null));
            verify(&*kept, Device::Urandom).unwrap();
        }

        // A regular file in its place is caught on every Unix.
        let file = Arc::new(File::open(A_FILE).unwrap());
        *source.handle.write().unwrap() = Some(Arc::clone(&file));
        let mut buf = [0u8; 64];
        source.fill(&mut buf).unwrap();
        assert_ne!(buf, [0u8; 64]);
        let kept = source.kept().unwrap();
        assert!(!Arc::ptr_eq(&kept, &file));
        verify(&*kept, Device::Urandom).unwrap();
    }

    #[test]
    fn an_injected_bad_handle_with_no_way_back_is_an_error() {
        // The kept handle is bad and the path leads to a wrong file too.
        let source = files(A_FILE, "/dev/random");
        *source.handle.write().unwrap() = Some(Arc::new(File::open(A_DIRECTORY).unwrap()));
        must_fail(&source, 64, "xbase.random.not_a_device");
        assert!(source.kept().is_none());
    }

    #[test]
    fn give_up_takes_out_only_the_handle_that_failed() {
        let source = Source::new(FakeOpener::good());
        source.fill(&mut [0u8; 4]).unwrap();
        let kept = source.kept().unwrap();
        let other = Arc::new(Fake::new(URANDOM));
        source.give_up(&other);
        assert!(Arc::ptr_eq(&source.kept().unwrap(), &kept));
        source.give_up(&kept);
        assert!(source.kept().is_none());
        source.give_up(&kept);
        assert!(source.kept().is_none());
    }

    #[test]
    fn open_and_keep_does_not_push_out_a_kept_handle() {
        let source = Source::new(FakeOpener::good());
        let first = source.open_and_keep().unwrap();
        let second = source.open_and_keep().unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        assert!(Arc::ptr_eq(&source.kept().unwrap(), &first));
    }

    // ----- locks and threads -----

    #[test]
    fn a_poisoned_lock_is_recovered() {
        // R26
        let source = Arc::new(files("/dev/urandom", "/dev/random"));
        source.fill(&mut [0u8; 8]).unwrap();
        let shared = Arc::clone(&source);
        let thread = std::thread::spawn(move || {
            let _guard = shared.handle.write().unwrap();
            panic!("poisoning the lock on purpose");
        });
        assert!(thread.join().is_err());
        assert!(source.handle.is_poisoned());
        let mut buf = [0u8; 32];
        source.fill(&mut buf).unwrap();
        assert_ne!(buf, [0u8; 32]);
        // Also through the paths that write to the slot.
        let kept = source.kept().unwrap();
        source.give_up(&kept);
        assert!(source.kept().is_none());
        source.fill(&mut buf).unwrap();
        assert!(source.kept().is_some());
        assert!(source.handle.is_poisoned());
    }

    #[test]
    fn the_poisoned_lock_of_the_program_is_recovered() {
        // R26
        // The same on the one source of the program. The other tests of
        // this file run beside it and must not notice.
        let thread = std::thread::spawn(|| {
            let _guard = SOURCE
                .handle
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            panic!("poisoning the lock on purpose");
        });
        assert!(thread.join().is_err());
        assert!(SOURCE.handle.is_poisoned());
        let mut buf = [0u8; 32];
        fill(&mut buf).unwrap();
        assert_ne!(buf, [0u8; 32]);
    }

    #[test]
    fn many_threads_share_one_source() {
        let source = Arc::new(files("/dev/urandom", "/dev/random"));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let source = Arc::clone(&source);
                std::thread::spawn(move || {
                    let mut seen = Vec::new();
                    for _ in 0..2_000 {
                        let mut buf = [0u8; 16];
                        source.fill(&mut buf).unwrap();
                        seen.push(buf);
                    }
                    seen
                })
            })
            .collect();
        let mut all: Vec<[u8; 16]> = Vec::new();
        for thread in threads {
            all.extend(thread.join().unwrap());
        }
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        // 16 000 draws of 128 bits: a repeat has a chance below 2^-100.
        assert_eq!(all.len(), count);
    }

    #[test]
    fn many_threads_with_handles_that_go_bad() {
        // Every handle is good for a few looks and then is `/dev/null`
        // for ever. Threads race through check, read, give up and reopen.
        // Every call must end in a full buffer or in an error with zeros,
        // and the state must stay usable.
        static STATS: [Option<Stat>; 8] = [
            Some(URANDOM),
            Some(URANDOM),
            Some(URANDOM),
            Some(URANDOM),
            Some(URANDOM),
            Some(URANDOM),
            Some(URANDOM),
            Some(NULL),
        ];
        let source = Arc::new(with_stats(&STATS, &STATS));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let source = Arc::clone(&source);
                std::thread::spawn(move || {
                    let mut good = 0usize;
                    for _ in 0..2_000 {
                        let mut buf = [0x55u8; 24];
                        match source.fill(&mut buf) {
                            Ok(()) => {
                                assert_eq!(buf, [0xAB; 24]);
                                good += 1;
                            }
                            Err(error) => {
                                assert_eq!(error.code(), "xbase.random.not_a_device");
                                assert_eq!(buf, [0u8; 24]);
                            }
                        }
                    }
                    good
                })
            })
            .collect();
        let good: usize = threads.into_iter().map(|t| t.join().unwrap()).sum();
        assert!(good > 0);
        assert!(source.urandom_opens() > 1);
    }
}
