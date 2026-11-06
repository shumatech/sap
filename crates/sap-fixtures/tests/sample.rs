// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Checks the local sample library against its record. Run with `cargo xtask test --sample`.

use sap_fixtures::{SampleLibrary, count_files, testdata_dir};

#[test]
#[ignore = "needs the sample library (cargo xtask sample-library)"]
fn sample_library_matches_its_record() {
    let dir = testdata_dir();
    let library = SampleLibrary::read(&dir).unwrap_or_else(|error| {
        panic!("no sample library in {}: {error}", dir.display());
    });
    assert!(!library.trees.is_empty(), "the record lists no trees");
    for tree in &library.trees {
        let counts = count_files(&dir.join(&tree.path))
            .unwrap_or_else(|error| panic!("{}: {error}", tree.path));
        assert_eq!(counts.audio, tree.audio_files, "{}", tree.path);
        assert_eq!(counts.images, tree.image_files, "{}", tree.path);
        assert!(counts.audio + counts.images > 0, "{} is empty", tree.path);
    }
}
