//! Sorting by an AI. Either a command-line AI the user already has (its own login, no key kept
//! here) is asked directly, or the user carries the question to any chat and the answer back.

use crate::{AppState, keep, learn, prepare, profile};
use serde::Serialize;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use wsm_core::ai::{self, Item};
use wsm_core::sort::Move;

/// The files of the last question: an answer only holds their numbers.
static ASKED: Mutex<Vec<Item>> = Mutex::new(vec![]);
/// The last answer, to lay it out again with or without years.
static ANSWER: Mutex<String> = Mutex::new(String::new());

/// The error the page answers with a sign-in.
const SIGN_IN: &str = "signin";

const TOOLS: &[(&str, &str)] = &[("claude", "Claude Code"), ("codex", "Codex")];

/// Where a command-line AI is installed.
fn find(tool: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::env::split_paths(&path).chain([profile().join(r".local\bin")]);
    dirs.filter(|d| d.is_absolute()).flat_map(|d| [d.join(format!("{tool}.exe")), d.join(format!("{tool}.cmd"))]).find(|p| p.is_file())
}

#[derive(Serialize)]
pub struct Ready {
    files: usize,
    /// Id and name of each AI installed on this PC.
    tools: Vec<(&'static str, &'static str)>,
    question: String,
}

/// Collects the loose files and writes the question. `language`: what the folder names should be in.
/// `deep`: with the first lines of each document.
#[tauri::command]
pub async fn ai_ready(language: String, deep: bool, app: AppHandle) -> Result<Ready, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut files = ai::loose(&profile());
        let starred = keep::get(&app).starred;
        files.retain(|f| keep::check(&app, &f.path.to_string_lossy()).is_ok() && !wsm_core::zones::touches(&f.path, &starred));
        let question = ai::question(&files, &if deep { peek(&files) } else { vec![] }, if language == "es" { "Spanish" } else { "English" });
        let ready = Ready { files: files.len(), tools: TOOLS.iter().copied().filter(|t| find(t.0).is_some()).collect(), question };
        *ASKED.lock().unwrap() = files;
        ready
    })
    .await
    .map_err(|e| e.to_string())
}

/// The other end of `peek`: paths come in as JSON, one line goes out per file.
pub fn peek_here() {
    let paths: Vec<String> = serde_json::from_reader(std::io::stdin()).unwrap_or_default();
    let mut out = std::io::stdout();
    for p in paths {
        if writeln!(out, "{}", wsm_core::peek::peek(p.as_ref())).and_then(|_| out.flush()).is_err() {
            return;
        }
    }
}

/// What each file holds, in short. Read in a process of its own: a broken document can crash or
/// hang the reader, and then only that file goes without.
fn peek(files: &[Item]) -> Vec<String> {
    let Ok(exe) = std::env::current_exe() else { return vec![] };
    let end = Instant::now() + Duration::from_secs(90);
    let mut notes: Vec<String> = vec![];
    while notes.len() < files.len() && Instant::now() < end {
        let rest: Vec<_> = files[notes.len()..].iter().map(|f| f.path.to_string_lossy()).collect();
        let Ok((out, ..)) = run_out(Command::new(&exe).arg("--peek"), &serde_json::to_string(&rest).unwrap_or_default(), Duration::from_secs(20)) else { break };
        notes.extend(String::from_utf8_lossy(&out).lines().take(rest.len()).map(String::from));
        // It stopped early: the next file did it.
        if notes.len() < files.len() {
            notes.push(String::new());
        }
    }
    notes
}

/// Saves the question as a file to drop into a chat, and returns where.
#[tauri::command]
pub fn ai_file(question: String, app: AppHandle) -> Result<String, String> {
    let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let f = dir.join("sort-my-files.md");
    std::fs::write(&f, question).map_err(|e| e.to_string())?;
    Ok(f.to_string_lossy().into())
}

/// Turns an answer (None: the last one again) into a plan, shown before anything moves.
#[tauri::command]
pub async fn ai_answer(answer: Option<String>, years: bool, app: AppHandle) -> Result<Vec<Move>, String> {
    tauri::async_runtime::spawn_blocking(move || plan(&app, answer, years)).await.map_err(|e| e.to_string())?
}

fn plan(app: &AppHandle, answer: Option<String>, years: bool) -> Result<Vec<Move>, String> {
    let mut last = ANSWER.lock().unwrap();
    if let Some(a) = answer {
        *last = a;
    }
    let mut plan = ai::plan(&ASKED.lock().unwrap(), &last, years);
    if plan.is_empty() {
        return Err("That answer has no folders with file numbers in it. Ask the AI again.".into());
    }
    prepare(app, &mut plan, false);
    learn::apply(app, &mut plan);
    app.state::<AppState>().0.lock().unwrap().plan = plan.clone();
    Ok(plan)
}

/// Asks an installed AI. File names come from anywhere, so it runs without tools, in an empty folder.
#[tauri::command]
pub async fn ai_run(tool: String, question: String, years: bool, app: AppHandle) -> Result<Vec<Move>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let name = TOOLS.iter().find(|t| t.0 == tool).ok_or("Unknown AI.")?.1;
        let exe = find(&tool).ok_or("That AI is not installed any more.")?;
        let dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?.join("ai");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let mut cmd = Command::new(exe);
        match tool.as_str() {
            "claude" => cmd.args(["-p", "--safe-mode", "--strict-mcp-config", "--no-session-persistence", "--model", "sonnet", "--system-prompt", "You sort file names into folders.", "--tools", ""]),
            _ => cmd.args(["exec", "--skip-git-repo-check", "--sandbox", "read-only", "-"]),
        };
        let answer = ask(cmd.current_dir(dir), &question, Duration::from_secs(300)).map_err(|e| if signed_out(&e) { SIGN_IN.into() } else { format!("{name}: {e}") })?;
        plan(&app, Some(answer), years)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Whether an AI's error means that its login is missing or ran out.
fn signed_out(error: &str) -> bool {
    let e = error.to_lowercase();
    ["authenticat", "oauth", "log in", "login", "logged in", "sign in", "signed in", "401", "unauthorized", "api key"].iter().any(|w| e.contains(w))
}

/// Opens the AI's own login, which shows its page in the browser, and waits until it is done. It gets a
/// console window: when the browser cannot report back, the code it shows is pasted there.
#[tauri::command]
pub async fn ai_login(tool: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = Command::new(find(&tool).ok_or("That AI is not installed any more.")?);
        cmd.args(if tool == "claude" { &["auth", "login"][..] } else { &["login"] });
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x10); // its own console
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        match wait(&mut child, Duration::from_secs(600))? {
            Some(true) => Ok(()),
            _ => Err("The sign-in was not finished.".into()),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Runs `cmd` with `input` and returns what it printed; an error holds what went wrong in its own words.
fn ask(cmd: &mut Command, input: &str, limit: Duration) -> Result<String, String> {
    let (out, err, ok) = run_out(cmd, input, limit)?;
    let (out, err) = [out, err].map(|b| String::from_utf8_lossy(&b).trim().to_string()).into();
    match ok {
        Some(true) => return Ok(out),
        None => return Err("no answer after 5 minutes.".into()),
        Some(false) => {}
    }
    let why = if err.is_empty() { out } else { err };
    Err(why.lines().last().unwrap_or("it stopped without saying why.").chars().take(300).collect())
}

/// What `cmd` printed, its errors, and whether it ended well (None: stopped at the limit).
pub fn run_out(cmd: &mut Command, input: &str, limit: Duration) -> Result<(Vec<u8>, Vec<u8>, Option<bool>), String> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(cmd, 0x0800_0000); // no console window
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    // Each pipe has its own thread: a full one would stop the others.
    let (mut stdin, input) = (child.stdin.take().unwrap(), input.to_string());
    std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    fn drain(mut p: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut b = vec![];
            let _ = p.read_to_end(&mut b);
            b
        })
    }
    let (out, err) = (drain(child.stdout.take().unwrap()), drain(child.stderr.take().unwrap()));
    let ok = wait(&mut child, limit)?;
    Ok((out.join().unwrap_or_default(), err.join().unwrap_or_default(), ok))
}

/// Whether the program ended well; None: stopped at the limit.
fn wait(child: &mut std::process::Child, limit: Duration) -> Result<Option<bool>, String> {
    let end = Instant::now() + limit;
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => return Ok(Some(s.success())),
            None if Instant::now() > end => {
                let _ = child.kill();
                return Ok(None);
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn knows_a_missing_login() {
        assert!(signed_out("Failed to authenticate: OAuth session expired and could not be refreshed"));
        assert!(signed_out("Invalid API key · Please run /login") && signed_out("unexpected status 401 Unauthorized"));
        assert!(!signed_out("no answer after 5 minutes.") && !signed_out("You've hit your usage limit"));
    }

    #[test]
    fn asks_a_program() {
        // `sort` echoes its input; far more than a pipe holds.
        let long = "School: 1\r\n".repeat(20_000);
        let got = ask(&mut Command::new("sort"), &long, Duration::from_secs(20)).unwrap();
        assert_eq!(got.lines().count(), 20_000);
        assert_eq!(ask(Command::new("cmd").args(["/c", "echo not signed in& exit 1"]), "", Duration::from_secs(20)), Err("not signed in".into()));
    }
}
