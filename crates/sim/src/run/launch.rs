// SPDX-License-Identifier: GPL-3.0-or-later
//! Starting outside programs (the simulator and the model compilers).

use std::io;
use std::thread;
use std::time::Duration;

/// Runs `launch` again when it fails with "text file busy" (ETXTBSY), at
/// most four times in all, 20 ms apart.
///
/// On Linux a program file that was just written, such as a wrapper script
/// or a freshly installed compiler, can stay open for a moment in a child
/// that another thread forked before its exec closed the file. Starting the
/// program in that window fails even though nothing is wrong with it, and a
/// short wait is enough for the file to close.
pub(crate) fn retry_busy<T>(mut launch: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    const TRIES: u32 = 4;
    const PAUSE: Duration = Duration::from_millis(20);
    let mut tries_left = TRIES;
    loop {
        match launch() {
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && tries_left > 1 => {
                tries_left -= 1;
                thread::sleep(PAUSE);
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tries_again_only_while_the_file_is_busy() {
        let mut calls = 0;
        let got = retry_busy(|| {
            calls += 1;
            if calls < 3 {
                Err(io::Error::from(io::ErrorKind::ExecutableFileBusy))
            } else {
                Ok(calls)
            }
        });
        assert_eq!(got.ok(), Some(3));

        let mut calls = 0;
        let got: io::Result<()> = retry_busy(|| {
            calls += 1;
            Err(io::Error::from(io::ErrorKind::ExecutableFileBusy))
        });
        assert!(got.is_err());
        assert_eq!(calls, 4);

        let mut calls = 0;
        let got: io::Result<()> = retry_busy(|| {
            calls += 1;
            Err(io::Error::from(io::ErrorKind::NotFound))
        });
        assert!(got.is_err());
        assert_eq!(calls, 1);
    }
}
