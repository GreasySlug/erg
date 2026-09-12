//! The standard library carried inside the executable (`build.rs` → `erg::embedded_lib`).
//!
//! Nothing else notices when it goes wrong: the compiler finds a library through
//! `ERG_PATH` or `~/.erg` on any machine that has ever built Erg, so an empty or
//! junk-filled table would pass every other test here and only fail for someone who
//! downloaded a binary.

use std::path::{Component, Path};

const PRELUDE: &str = "core/_erg_std_prelude.d.er";

#[test]
fn embedded_lib_holds_the_library() {
    let files = erg::embedded_lib::FILES;
    assert!(
        files.iter().any(|(path, _)| *path == PRELUDE),
        "the embedded library has no {PRELUDE}; compilation starts from it, so a binary \
         carrying this copy could not run a single program ({} files embedded)",
        files.len()
    );
    assert!(
        files.iter().any(|(path, _)| path.starts_with("pystd/")),
        "the embedded library has no `pystd`, so no Python module could be imported"
    );
    assert_eq!(
        erg::embedded_lib::ID.len(),
        16,
        "the id names the directory the copy is unpacked into: {}",
        erg::embedded_lib::ID
    );
}

#[test]
fn embedded_lib_paths_are_relative_and_clean() {
    for (path, _) in erg::embedded_lib::FILES {
        assert!(
            Path::new(path)
                .components()
                .all(|c| matches!(c, Component::Normal(_))),
            "{path} would be unpacked outside the directory meant for it"
        );
        // A tree where the Python side has been run once holds a virtualenv, caches and
        // build metadata beside the library. They are gitignored, so they are absent from
        // CI and from a published package, and embedding them would quietly put tens of
        // megabytes of one developer's machine into every binary. (Only the directories
        // are judged by their name: `lib/.gitignore` is a file of the library and ships
        // in the release archive too.)
        let mut dirs = path.split('/').collect::<Vec<_>>();
        let name = dirs.pop().unwrap_or_default();
        assert!(
            !dirs.iter().any(|part| part.starts_with('.')
                || part.ends_with(".egg-info")
                || *part == "__pycache__"),
            "{path} is not part of the library"
        );
        assert!(
            !name.ends_with(".pyc") && !name.ends_with(".so") && !name.ends_with(".pyd"),
            "{path} is built from the library, not part of it"
        );
    }
}
