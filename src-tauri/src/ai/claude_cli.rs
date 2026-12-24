//! Answers prompts through the locally installed Claude Code CLI (`claude -p`), with the login
//! that the CLI already has. No API key is stored or read by this app for this route.

use crate::ai::providers::{ChatMessage, InferenceRequest};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

/// Model aliases that the CLI resolves to the latest model of each family. A full model id
/// also works when typed.
pub const MODEL_ALIASES: &[&str] = &["fable", "haiku", "opus", "sonnet"];

const BINARY_NAME: &str = if cfg!(windows) {
    "claude.exe"
} else {
    "claude"
};

/// Install locations to search. An app started from Finder does not get the shell's PATH, so
/// the usual install folders are searched too.
fn candidate_paths(path_var: Option<std::ffi::OsString>, home: Option<PathBuf>) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = path_var
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = home {
        dirs.push(home.join(".local/bin"));
        dirs.push(home.join(".claude/local"));
        dirs.push(home.join(".npm-global/bin"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs.into_iter().map(|dir| dir.join(BINARY_NAME)).collect()
}

/// `CLAUDE_CLI_PATH` wins when set; otherwise the first installed `claude`.
fn find_binary() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("CLAUDE_CLI_PATH").filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    candidate_paths(std::env::var_os("PATH"), home)
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            "Claude Code CLI not found. Install it, or set CLAUDE_CLI_PATH to the `claude` binary."
                .to_string()
        })
}

fn base_command(binary: &Path) -> Command {
    let mut cmd = Command::new(binary);
    // Dropping the future (timeout or a cancelled prompt) must also stop the CLI.
    cmd.kill_on_drop(true).current_dir(std::env::temp_dir());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    cmd
}

/// The CLI answers every user message on stdin, so earlier turns go into the one message as text.
fn prompt_text(history: &[ChatMessage], user_prompt: &str) -> String {
    if history.is_empty() {
        return user_prompt.to_string();
    }
    let mut out = String::from("<conversation_history>\n");
    for msg in history {
        let role = if msg.role == "assistant" {
            "Assistant"
        } else {
            "User"
        };
        out.push_str(&format!("{role}: {}\n\n", msg.text));
    }
    out.push_str("</conversation_history>\n\nReply to this new message:\n");
    out.push_str(user_prompt);
    out
}

fn stdin_message(req: &InferenceRequest) -> String {
    let mut content = Vec::new();
    if let Some(jpeg) = &req.image_jpeg {
        content.push(json!({
            "type": "image",
            "source": { "type": "base64", "media_type": "image/jpeg", "data": BASE64.encode(jpeg) }
        }));
    }
    content.push(json!({ "type": "text", "text": prompt_text(&req.history, &req.user_prompt) }));
    let message = json!({ "type": "user", "message": { "role": "user", "content": content } });
    format!("{message}\n")
}

/// The system prompt in a private temporary file, deleted on drop. It can hold the user's resume,
/// and a command-line argument is visible to other programs and has a short limit on Windows.
struct PromptFile(PathBuf);

impl PromptFile {
    fn create(text: &str) -> std::io::Result<Self> {
        use std::io::Write as _;
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let path = std::env::temp_dir().join(format!(
            "opencluely-{}-{}-{nanos}.txt",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&path)?;
        let guard = Self(path);
        file.write_all(text.as_bytes())?;
        Ok(guard)
    }
}

impl Drop for PromptFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[derive(Debug, PartialEq)]
enum CliEvent {
    Text(String),
    /// The final result, with the whole answer.
    Done(String),
    Failed(String),
    Other,
}

fn parse_event(line: &str) -> CliEvent {
    // The CLI can print plain diagnostic lines between the JSON lines.
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return CliEvent::Other;
    };
    match value["type"].as_str() {
        Some("stream_event") => match value.pointer("/event/delta/text").and_then(Value::as_str) {
            Some(text) if !text.is_empty() => CliEvent::Text(text.to_string()),
            _ => CliEvent::Other,
        },
        Some("result") => {
            let text = value["result"].as_str().unwrap_or_default().to_string();
            if value["is_error"].as_bool() != Some(true) {
                return CliEvent::Done(text);
            }
            let detail = if text.is_empty() {
                value
                    .pointer("/errors/0")
                    .and_then(Value::as_str)
                    .or_else(|| value["subtype"].as_str())
                    .unwrap_or("unknown error")
                    .to_string()
            } else {
                text
            };
            CliEvent::Failed(detail)
        }
        _ => CliEvent::Other,
    }
}

pub async fn stream_response<F: FnMut(&str)>(
    model: &str,
    req: &InferenceRequest,
    on_raw_chunk: F,
) -> Result<(), String> {
    stream_from_binary(&find_binary()?, model, req, on_raw_chunk).await
}

async fn stream_from_binary<F: FnMut(&str)>(
    binary: &Path,
    model: &str,
    req: &InferenceRequest,
    mut on_raw_chunk: F,
) -> Result<(), String> {
    let system_prompt = PromptFile::create(&req.system_prompt)
        .map_err(|e| format!("Could not write the system prompt file: {e}"))?;
    let mut child = base_command(binary)
        .args(["-p", "--verbose", "--include-partial-messages"])
        .args(["--input-format", "stream-json"])
        .args(["--output-format", "stream-json"])
        .args(["--model", model])
        .arg("--system-prompt-file")
        .arg(&system_prompt.0)
        // A plain chat model: no tools, and none of the user's hooks, MCP servers or CLAUDE.md.
        .args(["--tools", ""])
        .args(["--safe-mode", "--strict-mcp-config"])
        .args(["--disable-slash-commands", "--no-session-persistence"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start {}: {e}", binary.display()))?;

    let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err("Could not connect to the Claude Code CLI".to_string());
    };

    // Written and drained beside the reader, so no full pipe can block the CLI.
    let input = stdin_message(req);
    tokio::spawn(async move {
        // A CLI that exits early closes the pipe; its own error is reported below.
        let _ = stdin.write_all(input.as_bytes()).await;
    });
    let stderr_task = tokio::spawn(async move {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes).await;
        String::from_utf8_lossy(&bytes).into_owned()
    });

    let mut lines = BufReader::new(stdout).lines();
    let mut got_text = false;
    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| format!("Claude Code CLI output could not be read: {e}"))?
    {
        match parse_event(&line) {
            CliEvent::Text(text) => {
                got_text = true;
                on_raw_chunk(&text);
            }
            CliEvent::Done(text) => {
                if !got_text {
                    if text.is_empty() {
                        return Err("Claude Code CLI sent no answer text".to_string());
                    }
                    on_raw_chunk(&text);
                }
                return Ok(());
            }
            CliEvent::Failed(err) => return Err(format!("Claude Code CLI error: {err}")),
            CliEvent::Other => {}
        }
    }

    // No result line: the CLI stopped early, for example on a flag that an old version lacks.
    let status = child
        .wait()
        .await
        .map_err(|e| format!("Claude Code CLI failed: {e}"))?;
    let detail: String = stderr_task
        .await
        .unwrap_or_default()
        .trim()
        .chars()
        .take(300)
        .collect();
    Err(format!(
        "Claude Code CLI stopped without an answer ({status}): {detail}"
    ))
}

/// Checks that the CLI is installed and starts. The route test then checks the login.
pub async fn verify() -> Result<String, String> {
    let binary = find_binary()?;
    let output = base_command(&binary)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| format!("Could not start {}: {e}", binary.display()))?;
    if !output.status.success() {
        return Err(format!("`claude --version` failed ({})", output.status));
    }
    let version = String::from_utf8_lossy(&output.stdout);
    Ok(format!("Found {} at {}", version.trim(), binary.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(history: Vec<ChatMessage>, image_jpeg: Option<Vec<u8>>) -> InferenceRequest {
        InferenceRequest {
            system_prompt: "You are helpful.".into(),
            history,
            user_prompt: "And in Rust?".into(),
            image_jpeg,
        }
    }

    #[test]
    fn stdin_is_one_line_with_history_and_image() {
        let history = vec![
            ChatMessage {
                role: "user".into(),
                text: "Reverse a list".into(),
            },
            ChatMessage {
                role: "assistant".into(),
                text: "Use reversed()".into(),
            },
        ];
        let line = stdin_message(&request(history, Some(vec![1, 2, 3])));
        assert_eq!(line.matches('\n').count(), 1);
        let value: Value = serde_json::from_str(&line).unwrap();
        let content = value.pointer("/message/content").unwrap();
        assert_eq!(content[0]["source"]["data"], "AQID");
        let text = content[1]["text"].as_str().unwrap();
        assert!(text.contains("User: Reverse a list"), "{text}");
        assert!(text.contains("Assistant: Use reversed()"), "{text}");
        assert!(text.ends_with("And in Rust?"), "{text}");
    }

    #[test]
    fn a_first_message_is_sent_unchanged() {
        assert_eq!(prompt_text(&[], "Hello"), "Hello");
    }

    #[test]
    fn reads_text_results_and_errors() {
        assert_eq!(
            parse_event(
                r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hi"}}}"#
            ),
            CliEvent::Text("Hi".into())
        );
        assert_eq!(
            parse_event(
                r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hidden"}}}"#
            ),
            CliEvent::Other
        );
        assert_eq!(
            parse_event(r#"{"type":"result","subtype":"success","is_error":false,"result":"Hi"}"#),
            CliEvent::Done("Hi".into())
        );
        assert_eq!(
            parse_event(
                r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in"}"#
            ),
            CliEvent::Failed("Not logged in".into())
        );
        assert_eq!(
            parse_event("[claude-code:unrecognized_model] {}"),
            CliEvent::Other
        );
    }

    #[test]
    fn searches_path_before_the_usual_folders() {
        let paths = candidate_paths(Some("/custom/bin".into()), Some("/home/me".into()));
        assert_eq!(paths[0], Path::new("/custom/bin").join(BINARY_NAME));
        assert!(paths.contains(&Path::new("/home/me/.local/bin").join(BINARY_NAME)));
    }

    #[test]
    fn the_system_prompt_file_is_private_and_deleted() {
        let file = PromptFile::create("My resume").unwrap();
        let path = file.0.clone();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "My resume");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(file);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn a_missing_binary_is_an_error() {
        let err = stream_from_binary(
            Path::new("/no/such/claude"),
            "sonnet",
            &request(Vec::new(), None),
            |_| panic!("no text expected"),
        )
        .await
        .unwrap_err();
        assert!(err.contains("Could not start"), "{err}");
    }

    /// Uses the real CLI and its login: `cargo test real_claude_cli -- --ignored`.
    #[tokio::test]
    #[ignore = "needs an installed, signed-in Claude Code CLI"]
    async fn real_claude_cli_answers_and_reports_a_bad_model() {
        let history = vec![ChatMessage {
            role: "user".into(),
            text: "The code word is PELICAN.".into(),
        }];
        let mut req = request(history, None);
        req.system_prompt = "End every reply with the word MANGO.".into();
        req.user_prompt = "What is the code word?".into();
        let mut text = String::new();
        stream_response("sonnet", &req, |chunk| text.push_str(chunk))
            .await
            .expect("the CLI must answer");
        assert!(text.contains("PELICAN"), "{text}");
        assert!(text.contains("MANGO"), "{text}");

        let err = stream_response("no-such-model", &req, |_| {})
            .await
            .expect_err("a bad model must fail");
        assert!(err.contains("Claude Code CLI error"), "{err}");
    }
}
