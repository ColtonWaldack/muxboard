//! Checks a platform assumption the whole design rests on: the Windows pseudo-console hands
//! the escape sequences muxboard reads to the daemon unchanged. If Windows ever stops doing
//! that, these fail and the fallback is to bundle a newer ConPTY.

#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

mod common;

use common::{attached_shell, read_until, TestDaemon};
use muxboard_core::ipc::Client;
use muxboard_core::model::Id;
use muxboard_core::protocol::{Frame, Request};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);

fn type_into(client: &mut Client, pane: Id, text: &str) {
    client.send(&Frame::Input { pane, data: text.as_bytes().to_vec() }).unwrap();
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Removes every OSC sequence (ESC ] ... terminated by BEL or ESC \).
fn strip_osc(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i..].starts_with(b"\x1b]") {
            let rest = &bytes[i..];
            let end = rest.iter().position(|b| *b == 0x07).map(|p| p + 1);
            let st = rest.windows(2).position(|w| w == b"\x1b\\").map(|p| p + 2);
            match [end, st].into_iter().flatten().min() {
                Some(len) => i += len,
                None => break,
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

#[cfg(windows)]
#[test]
fn conpty_passes_the_sequences_muxboard_reads() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    // $e is ESC and $s is the string terminator. The typed text is echoed back, but the echo
    // holds "$e", never a real ESC byte, so matching on ESC proves the sequence itself arrived.
    let emit = concat!(
        r#"$e=[char]27; $s="$e\"; [Console]::Write("#,
        r#""$e]7;file://localhost/C:/spike$s$e]9;hello-osc9$s$e]9;9;C:\spike$s"+"#,
        r#""$e]99;i=1:d=0;hello-osc99$s$e]777;notify;Title;hello-osc777$s"+"#,
        r#""$e]133;C$s$e]6973;run;cargo$s"); echo ('emit'+'-done')"#,
        "\r"
    );
    type_into(&mut client, pane, emit);
    let seen = read_until(&mut client, pane, b"emit-done", WAIT);
    let expected: [(&str, &[u8]); 7] = [
        ("OSC 7 folder", b"\x1b]7;file://localhost/C:/spike"),
        ("OSC 9 notification", b"\x1b]9;hello-osc9"),
        ("OSC 9;9 folder", b"\x1b]9;9;C:\\spike"),
        ("OSC 99 notification", b"\x1b]99;i=1:d=0;hello-osc99"),
        ("OSC 777 notification", b"\x1b]777;notify;Title;hello-osc777"),
        ("OSC 133 command mark", b"\x1b]133;C"),
        ("muxboard's private OSC", b"\x1b]6973;run;cargo"),
    ];
    for (name, bytes) in expected {
        assert!(contains(&seen, bytes), "{name} did not arrive; saw {:?}", String::from_utf8_lossy(&seen));
    }
}

#[cfg(windows)]
#[test]
fn conpty_passes_the_bell() {
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let pane = attached_shell(&mut client, &daemon.dir);
    type_into(&mut client, pane, "[Console]::Write([char]7); echo ('bell'+'-done')\r");
    let seen = read_until(&mut client, pane, b"bell-done", WAIT);
    // ConPTY ends its own title sequences with BEL, so only a BEL outside any OSC counts.
    assert!(
        strip_osc(&seen).contains(&0x07),
        "no bell outside an OSC; saw {:?}",
        String::from_utf8_lossy(&seen)
    );
}

/// Needs a WSL distro named Ubuntu. Run with MUXBOARD_TEST_WSL=1.
#[cfg(windows)]
#[test]
fn wsl_bash_with_an_injected_rcfile_reports_its_folder() {
    if std::env::var_os("MUXBOARD_TEST_WSL").is_none() {
        return;
    }
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), r"\tests\fixtures\osc7-rc.sh");
    let (drive, rest) = fixture.split_once(':').expect("an absolute Windows path");
    let rcfile = format!("/mnt/{}{}", drive.to_lowercase(), rest.replace('\\', "/"));
    let daemon = TestDaemon::start();
    let mut client = daemon.client();
    let command: Vec<String> =
        ["wsl.exe", "-d", "Ubuntu", "--cd", "~", "--", "bash", "--rcfile", &rcfile, "-i"].map(String::from).to_vec();
    let request = Request::OpenFolder { path: daemon.dir.to_string_lossy().into_owned(), command };
    let pane = client.request(request).unwrap().unwrap().unwrap()["pane"].as_u64().unwrap() as Id;
    client.request(Request::Attach { pane }).unwrap().unwrap();
    read_until(&mut client, pane, b"\x1b]7;file://", Duration::from_secs(60));
    type_into(&mut client, pane, "cd /tmp\n");
    read_until(&mut client, pane, b"/tmp\x1b\\", WAIT);
}

#[test]
fn strip_osc_removes_sequences_with_either_terminator() {
    assert_eq!(strip_osc(b"a\x1b]0;title\x07b\x1b]7;x\x1b\\c\x07"), b"abc\x07");
}
