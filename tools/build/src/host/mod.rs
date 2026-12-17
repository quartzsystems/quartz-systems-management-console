// Copyright (C), 2026 Quartz Systems. Some rights reserved. This work is
// licensed under the terms of the MIT license which can be found in the
// root directory of this project.

//! Host-side steps that are QS/MC's own: the doctor rows (the license
//! header check is `base/buildaid`'s), the console's catalogue, the
//! pins, the QEMU suite and the fuzzer's place (`base/buildaid::fuzz`
//! builds and runs it).

pub mod catalogue;
pub mod doctor;
pub mod pins;
pub mod testrun;

/// The fuzzer: `qsmcfuzz`, a workspace of its own, since QS/400's
/// fuzzer brings QS/400's `release` crate, which has the name of
/// QS/MC's.
pub const FUZZER: buildaid::fuzz::Fuzzer = buildaid::fuzz::Fuzzer {
    manifest: Some("tools/fuzz/Cargo.toml"),
    package: "qsmcfuzz",
    binary: "qsmcfuzz",
    corpus: "tools/fuzz/corpus",
};
