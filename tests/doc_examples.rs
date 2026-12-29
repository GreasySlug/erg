//! The examples of `doc/EN/syntax` have to be accepted by the compiler.
//!
//! The tag of a code block says what is expected of it:
//! - ` ```python ` type checks
//! - ` ```python,compile_fail ` is refused
//! - ` ```python,checker_ignore ` is not checked: another language, pseudocode, or a feature that
//!   does not exist yet

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Block {
    file: PathBuf,
    line: usize,
    should_fail: bool,
    code: String,
}

fn markdown_files(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            markdown_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "md") {
            files.push(path);
        }
    }
}

/// The blocks to be checked. One in a list is indented, and so is its code.
fn blocks(file: &Path) -> Vec<Block> {
    let text = std::fs::read_to_string(file).unwrap();
    let mut blocks = vec![];
    let mut lines = text.lines().enumerate();
    while let Some((i, line)) = lines.next() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let ticks = trimmed.len() - trimmed.trim_start_matches('`').len();
        if ticks < 3 {
            continue;
        }
        let (fence, tag) = trimmed.split_at(ticks);
        let code = lines
            .by_ref()
            .map(|(_, line)| line)
            .take_while(|line| line.trim() != fence)
            .map(|line| line.get(indent..).unwrap_or("").to_string() + "\n")
            .collect::<String>();
        let mut tags = tag.trim().split(',');
        let is_erg = matches!(tags.next(), Some("python" | "erg"));
        let tags = tags.collect::<Vec<_>>();
        if is_erg && !tags.contains(&"checker_ignore") {
            blocks.push(Block {
                file: file.to_path_buf(),
                line: i + 1,
                should_fail: tags.contains(&"compile_fail"),
                code,
            });
        }
    }
    blocks
}

/// What is wrong with the block, if anything
fn check(block: &Block, dir: &Path) -> Option<String> {
    let place = format!("{}:{}", block.file.display(), block.line);
    // the fence that closes the block is missing, and the text up to the next one is in it
    if block
        .code
        .lines()
        .any(|line| line.trim_start().starts_with("```"))
    {
        return Some(format!("{place}: the code block is not closed"));
    }
    std::fs::create_dir_all(dir).unwrap();
    let file = dir.join("doc.er");
    std::fs::write(&file, &block.code).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_erg"))
        .arg("check")
        .arg(&file)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .expect("failed to run erg");
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("panicked") {
        Some(format!("{place}: the compiler panicked\n{stderr}"))
    } else if block.should_fail && out.status.success() {
        Some(format!("{place}: is accepted, but tagged `compile_fail`"))
    } else if !block.should_fail && !out.status.success() {
        let stdout = String::from_utf8_lossy(&out.stdout);
        Some(format!("{place}: is refused\n{stdout}{stderr}"))
    } else {
        None
    }
}

#[test]
fn examples_of_the_documentation_are_right() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("doc/EN/syntax");
    let mut files = vec![];
    markdown_files(&root, &mut files);
    files.sort();
    let blocks = files.iter().flat_map(|f| blocks(f)).collect::<Vec<_>>();
    assert!(blocks.len() > 100, "only {} blocks found", blocks.len());

    let scratch = std::env::temp_dir().join(format!("erg_doc_examples_{}", std::process::id()));
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(vec![]);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(block) = blocks.get(i) else {
                        break;
                    };
                    if let Some(failure) = check(block, &scratch.join(i.to_string())) {
                        failures.lock().unwrap().push((i, failure));
                    }
                }
            });
        }
    });
    let _ = std::fs::remove_dir_all(&scratch);
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    let failures = failures.into_iter().map(|(_, f)| f).collect::<Vec<_>>();
    assert!(
        failures.is_empty(),
        "{} of {} examples are wrong:\n\n{}",
        failures.len(),
        blocks.len(),
        failures.join("\n\n")
    );
}
