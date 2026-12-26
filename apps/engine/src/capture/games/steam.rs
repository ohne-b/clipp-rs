use super::{read_small, same_path};
#[cfg(windows)]
use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr};
use std::{
    fs::{self, File},
    io::{BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
#[cfg(windows)]
use windows_sys::{
    Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW},
    core::w,
};

pub(super) fn game(
    apps: &Path,
    install: &Path,
    exe: &Path,
    engine_layout: bool,
    exe_name: &str,
) -> Option<(String, u32)> {
    let relative = exe.strip_prefix(install).ok()?;
    for entry in fs::read_dir(apps).ok()?.take(2048).flatten() {
        let filename = entry.file_name();
        let name = filename.to_string_lossy();
        let Some(id) = name
            .strip_prefix("appmanifest_")
            .and_then(|s| s.strip_suffix(".acf"))
            .and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        let Some(bytes) = read_small(&entry.path(), 64 * 1024) else {
            continue;
        };
        let Ok(acf) = std::str::from_utf8(&bytes) else {
            continue;
        };
        let value = |key| {
            acf.lines().find_map(|line| {
                let fields: Vec<_> = line.trim().split('"').collect();
                (fields.len() == 5 && fields[1] == key).then(|| fields[3])
            })
        };
        if !install
            .file_name()?
            .eq_ignore_ascii_case(value("installdir").unwrap_or(""))
        {
            continue;
        }
        let title = value("name")?.to_owned();
        let info = apps
            .parent()
            .map(|root| root.join("appcache/appinfo.vdf"))
            .filter(|p| p.is_file())
            .or_else(|| steam_home().map(|p| p.join("appcache/appinfo.vdf")))
            .and_then(|p| app_info(&p, id, relative));
        return match info {
            Some((game, launch)) => (game
                && (launch || engine_layout || super::title_key(&title) == exe_name))
                .then_some((title, id)),
            None => engine_layout.then_some((title, id)),
        };
    }
    None
}

#[cfg(target_os = "linux")]
fn steam_home() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    [
        ".local/share/Steam",
        ".steam/steam",
        ".var/app/com.valvesoftware.Steam/data/Steam",
    ]
    .into_iter()
    .map(|dir| home.join(dir))
    .find(|root| root.is_absolute() && root.join("appcache/appinfo.vdf").is_file())
}

#[cfg(windows)]
fn steam_home() -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Valve\\Steam"),
            w!("SteamPath"),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let path: PathBuf = OsString::from_wide(&buf[..buf.iter().position(|&w| w == 0)?]).into();
    (status == 0 && super::local_drive(&path)).then_some(path)
}

fn word(reader: &mut impl Read) -> Option<u32> {
    let mut value = [0; 4];
    reader.read_exact(&mut value).ok()?;
    Some(u32::from_le_bytes(value))
}

// Steam stores the app type and registered launch executables in the local binary KeyValues cache.
fn app_info(path: &Path, id: u32, exe: &Path) -> Option<(bool, bool)> {
    let mut file = BufReader::new(File::open(path).ok()?);
    let version = word(&mut file)?;
    if !matches!(version, 0x07564428 | 0x07564429) || word(&mut file)? != 1 {
        return None;
    }
    let mut strings = Vec::new();
    if version == 0x07564429 {
        let mut offset = [0; 8];
        file.read_exact(&mut offset).ok()?;
        file.seek(SeekFrom::Start(u64::from_le_bytes(offset)))
            .ok()?;
        let count = word(&mut file)? as usize;
        if count > 100_000 {
            return None;
        }
        (&mut file).take(4 << 20).read_to_end(&mut strings).ok()?;
        if strings.iter().filter(|&&b| b == 0).count() < count {
            return None;
        }
        file.seek(SeekFrom::Start(16)).ok()?;
    }
    let keys: Vec<_> = strings.split(|&b| b == 0).take(100_000).collect();
    for _ in 0..65_536 {
        let app = word(&mut file)?;
        if app == 0 {
            break;
        }
        let size = word(&mut file)?;
        if app != id {
            file.seek_relative(i64::from(size)).ok()?;
            continue;
        }
        let len = size.checked_sub(60)? as usize;
        if len > 2 << 20 {
            return None;
        }
        file.seek_relative(60).ok()?;
        let mut data = vec![0; len];
        file.read_exact(&mut data).ok()?;
        return classify(
            &data,
            (version == 0x07564429).then_some(keys.as_slice()),
            exe,
        );
    }
    None
}

fn string<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
    let end = data.iter().position(|&b| b == 0)?;
    let value = data.split_off(..end)?;
    data.split_off(..1)?;
    Some(value)
}

fn matches_launch_path(launch: &str, exe: &Path) -> bool {
    let matches = |path: &Path| same_path(path.strip_prefix(".").unwrap_or(path), exe);
    // Steam's Proton entries use Windows separators. The window owner
    // has already been resolved to a case-sensitive local path.
    if cfg!(target_os = "linux")
        && launch.contains('\\')
        && exe
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
    {
        return matches(Path::new(&launch.replace('\\', "/")));
    }
    matches(Path::new(launch))
}

fn classify(mut data: &[u8], keys: Option<&[&[u8]]>, exe: &Path) -> Option<(bool, bool)> {
    let mut parents = Vec::new();
    let mut game = None;
    let mut launch = false;
    while let Some((&ty, rest)) = data.split_first() {
        data = rest;
        if ty == 8 {
            if parents.pop().is_none() {
                break;
            }
            continue;
        }
        let key = if let Some(keys) = keys {
            *keys.get(word(&mut data)? as usize)?
        } else {
            string(&mut data)?
        };
        match ty {
            0 if parents.len() < 32 => parents.push(key),
            1 => {
                let val = string(&mut data)?;
                match parents.as_slice() {
                    [b"appinfo", b"common"] if key == b"type" => {
                        game = Some(
                            [b"game".as_slice(), b"demo", b"mod"]
                                .iter()
                                .any(|v| val.eq_ignore_ascii_case(v)),
                        );
                    }
                    [b"appinfo", b"config", b"launch", _] if key == b"executable" => {
                        if let Ok(path) = std::str::from_utf8(val) {
                            launch |= matches_launch_path(path, exe);
                        }
                    }
                    _ => {}
                }
            }
            2..=4 | 6 => {
                data = data.get(4..)?;
            }
            7 | 10 => {
                data = data.get(8..)?;
            }
            _ => return None,
        }
    }
    Some((game?, launch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_app_id_from_the_matching_install() {
        let root = tempfile::tempdir().unwrap();
        let apps = root.path().join("steamapps");
        fs::create_dir(&apps).unwrap();
        let install = apps.join("common/RocketLeague");
        fs::write(
            apps.join("appmanifest_252950.acf"),
            "\"installdir\" \"RocketLeague\"\n\"name\" \"Rocket League\"",
        )
        .unwrap();
        assert_eq!(
            game(
                &apps,
                &install,
                &install.join("RocketLeague.exe"),
                true,
                "rocketleague"
            ),
            Some(("Rocket League".into(), 252950))
        );
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn proton_launch_paths_use_local_separators_and_exact_case() {
        let blob = b"\0appinfo\0\0common\0\x01type\0Game\0\x08\0config\0\0launch\0\x000\0\x01executable\0.\\bin\\Play.exe\0\x08\x08\x08\x08\x08";
        assert_eq!(
            classify(blob, None, Path::new("bin/Play.exe")),
            Some((true, true))
        );
        for path in ["bin/play.exe", "Play.exe", "other/Play.exe"] {
            assert_eq!(classify(blob, None, Path::new(path)), Some((true, false)));
        }
        assert!(matches_launch_path("./bin/arena", Path::new("bin/arena")));
        assert!(!matches_launch_path(r"bin\arena", Path::new("bin/arena")));
    }

    #[test]
    fn steam_uses_app_type_and_the_registered_launch_path() {
        let blob = b"\0appinfo\0\0common\0\x01type\0Game\0\x08\0config\0\0launch\0\x000\0\x01executable\0bin/Play.exe\0\x08\x08\x08\x08\x08";
        assert_eq!(
            classify(
                blob,
                None,
                Path::new(if cfg!(windows) {
                    r"BIN\play.exe"
                } else {
                    "bin/Play.exe"
                })
            ),
            Some((true, true))
        );
        assert_eq!(
            classify(blob, None, Path::new("other.exe")),
            Some((true, false))
        );
        let utility = b"\0appinfo\0\0common\0\x01type\0Application\0\x08\x08\x08";
        assert_eq!(
            classify(utility, None, Path::new("browser.exe")),
            Some((false, false))
        );
    }
}
