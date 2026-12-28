//! Notification only. The feed supplies version and platform metadata.
//! Neither downloads nor arbitrary links are accepted from the server.
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
};

pub const CHECKING: &str = "Checking for updates…";
const FEED: &str = "https://astricx.com/airedit/updates.json";
pub const DOWNLOAD: &str = "https://astricx.com/airedit/#downloads";
const MAX: usize = 16 * 1024;
const DAY: i64 = 86_400;

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(from = "SavedPreferences")]
pub struct Preferences {
    #[serde(rename = "daily")]
    pub automatic: bool,
    pub last_attempt: Option<i64>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            automatic: true,
            last_attempt: None,
        }
    }
}

// 1.0.0 wrote automatic=false even when the user never touched the switch.
// An attempt was recorded only while enabled. Preserve an identifiable opt-out
// and use a distinct field so even turning checks off before the first request sticks.
#[derive(Deserialize)]
struct SavedPreferences {
    daily: Option<bool>,
    automatic: Option<bool>,
    last_attempt: Option<i64>,
}

impl From<SavedPreferences> for Preferences {
    fn from(saved: SavedPreferences) -> Self {
        let opted_out = saved.automatic == Some(false) && saved.last_attempt.is_some();
        Self {
            automatic: saved.daily.unwrap_or(!opted_out),
            last_attempt: saved.last_attempt,
        }
    }
}

impl Preferences {
    pub fn delay(self, now: i64) -> Option<i64> {
        self.automatic.then(|| match self.last_attempt {
            Some(last) if last > 0 && last <= now => (DAY - (now - last)).max(0),
            _ => 0,
        })
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Release(Version);

impl Release {
    pub fn version(&self) -> String {
        self.0.to_string()
    }

    pub fn details(&self) -> String {
        format!(
            "https://github.com/Astricx-Technologies/AirEdit/releases/tag/v{}",
            self.0
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Available(Release),
    Current,
    Empty,
    Unsupported,
    Offline,
    Invalid,
    MissingClient,
}

impl Outcome {
    pub fn notice(&self) -> &'static str {
        match self {
            Self::Available(_) => "Update available",
            Self::Empty => "No stable release has been published yet.",
            Self::Unsupported => "No stable update is available for this platform.",
            Self::Current => "AirEdit is up to date.",
            Self::Offline => "Update service unavailable. Try again later.",
            Self::Invalid => "Could not verify update information. Try again later.",
            Self::MissingClient => "Update check unavailable. System curl is missing.",
        }
    }
}

#[derive(Deserialize)]
struct Feed {
    schema: u8,
    // Explicit null is a valid pre-release feed. A missing field is malformed.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    stable: Option<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    version: String,
    tag: String,
    platforms: Vec<String>,
}

fn platform(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Some("macos-arm64"),
        ("macos", "x86_64") => Some("macos-x64"),
        ("windows", "x86_64") => Some("windows-x64"),
        ("windows", "aarch64") => Some("windows-arm64"),
        ("linux", "x86_64") => Some("linux-x64"),
        ("linux", "aarch64") => Some("linux-arm64"),
        _ => None,
    }
}

fn interpret(bytes: &[u8], installed: &str, target: &str) -> Outcome {
    if bytes.len() > MAX {
        return Outcome::Invalid;
    }
    let Ok(Feed { schema: 1, stable }) = serde_json::from_slice(bytes) else {
        return Outcome::Invalid;
    };
    let Some(entry) = stable else {
        return Outcome::Empty;
    };
    if entry.version.len() > 80 || entry.tag != format!("v{}", entry.version) {
        return Outcome::Invalid;
    }
    let (Ok(version), Ok(installed)) = (Version::parse(&entry.version), Version::parse(installed))
    else {
        return Outcome::Invalid;
    };
    if !version.pre.is_empty() || version.to_string() != entry.version {
        return Outcome::Invalid;
    }
    if !entry.platforms.iter().any(|p| p == target) {
        return Outcome::Unsupported;
    }
    if !version.cmp_precedence(&installed).is_gt() {
        return Outcome::Current;
    }
    Outcome::Available(Release(version))
}

#[cfg(windows)]
fn client() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }
    let mut path = [0u16; 512];
    // Use the system directory, never a tool supplied by an open workspace.
    let n = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
    (n > 0 && n < path.len())
        .then(|| PathBuf::from(std::ffi::OsString::from_wide(&path[..n])).join("curl.exe"))
}

#[cfg(not(windows))]
fn client() -> Option<PathBuf> {
    ["/usr/bin/curl", "/bin/curl"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
}

fn request(path: PathBuf) -> Command {
    let mut cmd = Command::new(path);
    // Keep -q first so user curl options cannot add cookies, redirects or output files.
    cmd.args([
        "-q",
        "--silent",
        "--fail",
        "--proto",
        "=https",
        "--max-redirs",
        "0",
        "--connect-timeout",
        "3",
        "--max-time",
        "6",
        "--max-filesize",
        &MAX.to_string(),
        "--user-agent",
        "AirEdit",
        "--write-out",
        "\n%{http_code}",
        FEED,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd
}

fn fetch() -> Result<Vec<u8>, Outcome> {
    let mut child = request(client().ok_or(Outcome::MissingClient)?)
        .spawn()
        .map_err(|_| Outcome::MissingClient)?;
    let mut bytes = Vec::new();
    // Bound stdout even if an older system curl receives a chunked response.
    let read = child
        .stdout
        .take()
        .ok_or(Outcome::Offline)?
        .take((MAX + 5) as u64)
        .read_to_end(&mut bytes);
    if read.is_err() || bytes.len() > MAX + 4 {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Outcome::Invalid);
    }
    if !child.wait().is_ok_and(|status| status.success()) {
        return Err(Outcome::Offline);
    }
    Ok(bytes)
}

fn check_with(
    fetch: impl FnOnce() -> Result<Vec<u8>, Outcome>,
    target: Option<&str>,
    installed: &str,
) -> Outcome {
    let Some(target) = target else {
        return Outcome::Unsupported;
    };
    let response = match fetch() {
        Ok(bytes) => bytes,
        Err(e) => return e,
    };
    let Some(body) = response.strip_suffix(b"\n200") else {
        return Outcome::Offline;
    };
    interpret(body, installed, target)
}

pub fn check() -> Outcome {
    check_with(
        fetch,
        platform(std::env::consts::OS, std::env::consts::ARCH),
        env!("CARGO_PKG_VERSION"),
    )
}

const LIVE: &str = r#"{"schema":1,"stable":{"version":"1.0.1","tag":"v1.0.1","platforms":["macos-arm64","windows-x64","linux-x64"]}}"#;

pub(crate) fn empty_sample() -> Outcome {
    check_with(
        || Ok(b"{\"schema\":1,\"stable\":null}\n200".to_vec()),
        Some("linux-x64"),
        "1.0.0",
    )
}

pub(crate) fn sample() -> Outcome {
    check_with(
        || Ok(format!("{LIVE}\n200").into_bytes()),
        Some("macos-arm64"),
        "1.0.0",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const EMPTY: &[u8] = br#"{"schema":1,"stable":null}"#;
    const MAC: &str = "macos-arm64";

    #[test]
    fn platform_tag_and_destinations() {
        for (os, arch) in [
            ("macos", "aarch64"),
            ("windows", "x86_64"),
            ("linux", "x86_64"),
        ] {
            let target = platform(os, arch).unwrap();
            let Outcome::Available(r) = interpret(LIVE.as_bytes(), "1.0.0", target) else {
                panic!()
            };
            assert_eq!(
                r.details(),
                "https://github.com/Astricx-Technologies/AirEdit/releases/tag/v1.0.1"
            );
        }
        assert_eq!(DOWNLOAD, "https://astricx.com/airedit/#downloads");
        assert_eq!(
            interpret(LIVE.as_bytes(), "1.0.0", "macos-x64"),
            Outcome::Unsupported
        );
        assert_eq!(
            check_with(|| panic!("no request"), platform("linux", "arm"), "1.0.0"),
            Outcome::Unsupported
        );
        let untrusted = LIVE.replace("\"tag\"", r#""url":"https://example.invalid","tag""#);
        assert_eq!(
            interpret(untrusted.as_bytes(), "1.0.0", MAC),
            interpret(LIVE.as_bytes(), "1.0.0", MAC)
        );
    }

    #[test]
    fn precedence_ignores_build_and_rejects_preview_releases() {
        for (app, release, available) in [
            ("1.9.0", "1.10.0", true),
            ("2.0.0", "1.99.99", false),
            ("1.0.1-rc.1", "1.0.1", true),
            ("1.0.1", "1.0.1", false),
            ("1.0.1+1", "1.0.1+2", false),
        ] {
            let outcome = interpret(LIVE.replace("1.0.1", release).as_bytes(), app, MAC);
            assert_eq!(matches!(outcome, Outcome::Available(_)), available);
            if !available {
                assert_eq!(outcome, Outcome::Current);
            }
        }
        for bad in [
            "1.2",
            "01.1.0",
            "2.0.0-beta",
            "2.0.0/extra",
            "2.0.0?url",
            "../x",
            "2.0.0 #",
        ] {
            assert_eq!(
                interpret(LIVE.replace("1.0.1", bad).as_bytes(), "1.0.0", MAC),
                Outcome::Invalid
            );
        }
    }

    #[test]
    fn missing_offline_redirect_and_malformed_are_separate_from_empty() {
        assert_eq!(interpret(EMPTY, "1.0.0", MAC), Outcome::Empty);
        for status in ["301", "404", "503", ""] {
            assert_eq!(
                check_with(
                    || Ok(format!("{LIVE}\n{status}").into_bytes()),
                    Some(MAC),
                    "1.0.0"
                ),
                Outcome::Offline
            );
        }
        assert_eq!(
            check_with(|| Err(Outcome::Offline), Some(MAC), "1.0.0"),
            Outcome::Offline
        );
        for data in [
            r#"{"schema":1}"#,
            r#"{"schema":2,"stable":null}"#,
            r#"{"schema":1,"stable":{}}"#,
            "",
            "<html/>",
            &LIVE.replace("v1.0.1", "v2.0.0"),
            &LIVE.replace("v1.0.1", "v1.0.1/other"),
        ] {
            assert_eq!(interpret(data.as_bytes(), "1.0.0", MAC), Outcome::Invalid);
        }
        assert_eq!(interpret(&vec![0; MAX + 1], "1.0.0", MAC), Outcome::Invalid);
    }

    #[test]
    fn local_worker_fixtures_include_http_framing_and_client_failure() {
        assert!(matches!(sample(), Outcome::Available(_)));
        assert_eq!(empty_sample(), Outcome::Empty);
        assert_eq!(
            check_with(|| Err(Outcome::MissingClient), Some(MAC), "1.0.0"),
            Outcome::MissingClient
        );
        assert_eq!(
            check_with(|| Ok(b"bad json\n200".to_vec()), Some(MAC), "1.0.0"),
            Outcome::Invalid
        );
        assert_eq!(
            check_with(
                || Ok(format!("{LIVE}\n200").into_bytes()),
                Some("linux-arm64"),
                "1.0.0"
            ),
            Outcome::Unsupported
        );
        assert_eq!(
            check_with(
                || Ok(format!("{LIVE}\n200").into_bytes()),
                Some("windows-x64"),
                "1.0.1"
            ),
            Outcome::Current
        );
    }

    #[test]
    fn migrates_the_old_default_once_and_remembers_early_opt_out() {
        let read = |json: &str| serde_json::from_str::<Preferences>(json).unwrap();
        assert!(read("{}").automatic);
        assert!(read(r#"{"automatic":false,"last_attempt":null}"#).automatic);
        assert!(!read(r#"{"automatic":false,"last_attempt":20}"#).automatic);
        assert_eq!(
            read(r#"{"automatic":true,"last_attempt":20}"#).delay(22),
            Some(DAY - 2)
        );
        let disabled = Preferences {
            automatic: false,
            last_attempt: None,
        };
        let saved = serde_json::to_string(&disabled).unwrap();
        assert_eq!(read(&saved).delay(999), None);
    }

    #[test]
    fn scheduled_checks_default_on_throttled_and_metadata_only() {
        let mut p = Preferences::default();
        assert_eq!(p.delay(400), Some(0));
        p.last_attempt = Some(400);
        let restored: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        assert_eq!(restored.delay(402), Some(DAY - 2));
        assert_eq!(p.delay(400 + DAY), Some(0));
        let cmd = request("curl".into());
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(args.first(), Some(&"-q"));
        assert_eq!(args.last(), Some(&FEED));
        assert!(args.windows(2).any(|a| a == ["--max-time", "6"]));
        assert!(!args.iter().any(|a| matches!(
            *a,
            "-L" | "--location" | "--insecure" | "--data" | "--cookie"
        )));
    }
}
