//! Developer scenario reload. Retail MJO files take the ordinary VFS path.
//! The SDK compiler writes beside its input, so give it a private copy of the
//! project's sources and publish the object only after parsing it successfully.
use crate::{storage::write_atomic, vfs::Vfs};
use formats::script::MjoFile;
use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, SystemTime},
};

type Result<T> = std::result::Result<T, String>;

#[derive(Default)]
pub(super) struct Compiler {
    jobs: HashMap<String, Job>,
}

struct Job {
    source: PathBuf,
    modified: SystemTime,
    output: PathBuf,
    cancelled: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<Vec<u8>>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

fn modified(path: &Path) -> io::Result<SystemTime> {
    fs::metadata(path)?.modified()
}

fn needs_build(object: &Path, source: SystemTime) -> bool {
    modified(object)
        .ok()
        .and_then(|time| time.checked_add(Duration::from_micros(4)))
        .is_none_or(|object_time| source > object_time)
}

impl Compiler {
    /// True means that the host can now resolve the compiled MJO.
    pub fn refresh(&mut self, vfs: &Vfs, name: &str) -> Result<bool> {
        if let Some(job) = self.jobs.get(name) {
            let result = match job.result.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return Ok(false),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Err("Majiro compiler worker stopped".into())
                }
            };
            let job = self.jobs.remove(name).unwrap();
            let result = result?;
            if modified(&job.source).map_err(|e| e.to_string())? != job.modified {
                return Ok(false);
            }
            if needs_build(&job.output, job.modified) {
                write_atomic(&job.output, &result)?;
            }
            vfs.register_compiled_object(name, job.output.clone());
            return Ok(true);
        }
        let stem = Path::new(name)
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("invalid Majiro script name")?;
        let Some((root, source)) = ["txt", "mjs"]
            .iter()
            .find_map(|ext| vfs.source_file(&format!("{stem}.{ext}")))
        else {
            return Ok(true);
        };
        let output = source.with_extension("mjo");
        let stamp = modified(&source).map_err(|e| e.to_string())?;
        if !needs_build(&output, stamp) {
            vfs.register_compiled_object(name, output);
            return Ok(true);
        }
        // Imported games cannot select or supply the host program to execute.
        let program = std::env::var_os("AETHER_MAJIRO_COMPILER").map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_file())
            .ok_or("Majiro source needs compilation. Set AETHER_MAJIRO_COMPILER to the absolute path of the trusted SDK compiler or its launcher.")?;
        let job = Job::start(root, source, stamp, output, program)?;
        self.jobs.insert(name.to_owned(), job);
        Ok(false)
    }
}

impl Job {
    fn start(
        root: PathBuf,
        source: PathBuf,
        modified: SystemTime,
        output: PathBuf,
        program: PathBuf,
    ) -> Result<Self> {
        let (sender, result) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let relative = source
            .strip_prefix(&root)
            .map_err(|e| e.to_string())?
            .to_owned();
        thread::Builder::new()
            .name("Majiro scenario compiler".into())
            .spawn(move || {
                let result = compile(&program, &root, &relative, &stop).map_err(|e| e.to_string());
                let _ = sender.send(result);
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            source,
            modified,
            output,
            cancelled,
            result,
        })
    }
}

fn compile(
    program: &Path,
    root: &Path,
    source: &Path,
    cancelled: &AtomicBool,
) -> io::Result<Vec<u8>> {
    let stage = tempfile::tempdir()?;
    if stage.path().canonicalize()?.starts_with(root) {
        return Err(io::Error::other(
            "the compiler staging directory must be outside the source project",
        ));
    }
    copy_sources(root, stage.path(), cancelled)?;
    let input = stage.path().join(source);
    let mut arg = OsString::from("/s");
    arg.push(
        input
            .file_name()
            .ok_or_else(|| io::Error::other("missing scenario filename"))?,
    );
    let cwd = input
        .parent()
        .ok_or_else(|| io::Error::other("missing scenario directory"))?;
    if !input.is_file() {
        return Err(io::Error::other(
            "the Majiro scenario source was unavailable",
        ));
    }
    let mut child = Command::new(program)
        .args(["/f", "/t", "/d", "/txt"])
        .arg(arg)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    loop {
        if cancelled.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "scenario reload cancelled",
            ));
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(io::Error::other(format!(
                    "Majiro compiler exited with {status}"
                )));
            }
            break;
        }
        thread::sleep(Duration::from_millis(16));
    }
    let object = input.with_extension("mjo");
    let bytes = fs::read(&object)?;
    MjoFile::parse(&bytes).map_err(io::Error::other)?;
    Ok(bytes)
}

// SDK projects include headers and tables under arbitrary names. Stage text
// inputs irrespective of their suffix. Exclude the installed binary resources.
fn copy_sources(from: &Path, to: &Path, cancelled: &AtomicBool) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        if cancelled.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let entry = entry?;
        let kind = entry.file_type()?;
        let input = entry.path();
        let output = to.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir(&output)?;
            copy_sources(&input, &output, cancelled)?;
        } else if kind.is_file() {
            // Do not stage an old object even if its first block looks textual.
            if input
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("mjo"))
            {
                continue;
            }
            let mut header = [0; 1024];
            let count = fs::File::open(&input)?.read(&mut header)?;
            let bytes = &header[..count];
            if bytes.starts_with(&[0xff, 0xfe])
                || bytes.starts_with(&[0xfe, 0xff])
                || (!bytes.starts_with(b"MZ") && !bytes.contains(&0))
            {
                fs::copy(input, output)?;
            }
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn hot_reload_publishes_only_parseable_compiler_output() {
        let project = tempfile::tempdir().unwrap();
        let sdk = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let update = root.join("update1");
        fs::create_dir(&update).unwrap();
        let scenario = update.join("route one.mjs");
        fs::write(&scenario, "#include \"../common.header\"").unwrap();
        fs::write(root.join("common.header"), "included").unwrap();
        let output = scenario.with_extension("mjo");
        let vfs = Vfs::installed(&root).unwrap();
        let stamp = modified(&scenario).unwrap();
        let key = "route one.mjo";
        let program = sdk.path().join("sdk-launcher");
        let mut engine = Compiler::default();
        let mut run = |body: &str| {
            fs::write(&program, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
            let job = Job::start(
                root.clone(),
                scenario.clone(),
                stamp,
                output.clone(),
                program.clone(),
            )
            .unwrap();
            engine.jobs.insert(key.into(), job);
            let t = std::time::Instant::now();
            loop {
                match engine.refresh(&vfs, key) {
                    Ok(false) if t.elapsed() < Duration::from_secs(5) => {
                        thread::sleep(Duration::from_millis(5))
                    }
                    other => break other,
                }
            }
        };
        fs::write(&output, "prior object").unwrap();
        assert!(run("printf invalid > 'route one.mjo'").is_err());
        assert_eq!(fs::read(&output).unwrap(), b"prior object");
        fs::remove_file(&output).unwrap();
        let mut object = b"MajiroObjV1.000\0".to_vec();
        object.resize(32, 0);
        let octal: String = object.iter().map(|b| format!("\\{b:03o}")).collect();
        let body = format!(
            r#"
test "$#" = 5 && test "$1 $2 $3 $4" = "/f /t /d /txt"
test "$5" = "/sroute one.mjs" && test -f "route one.mjs"
test "$(cat ../common.header)" = included
printf '{octal}' > 'route one.mjo'
"#
        );
        assert_eq!(run(&body), Ok(true));
        assert_eq!(vfs.find(key).unwrap(), object);
        assert_eq!(engine.refresh(&vfs, key), Ok(true));
    }
}
