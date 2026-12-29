fn main() {
    let zstd = "../vendor/zstd-1.6.0/lib";
    let lz4 = "../vendor/lz4-1.12.0/lib";
    for dir in [zstd, lz4, "../codec"] {
        println!("cargo:rerun-if-changed={dir}");
    }
    let mut build = cc::Build::new();
    build
        .include(lz4)
        .include(zstd)
        .define("ZSTD_DISABLE_ASM", "1")
        .define("ZSTD_LEGACY_SUPPORT", "0")
        .file("../codec/record.c")
        .file(format!("{lz4}/lz4.c"));
    for dir in ["common", "compress", "decompress"] {
        let mut files: Vec<_> = std::fs::read_dir(format!("{zstd}/{dir}"))
            .expect("Run scripts/codecs.ps1 first")
            .map(|f| f.unwrap().path())
            .filter(|p| p.extension().is_some_and(|s| s == "c"))
            .collect();
        files.sort();
        build.files(files);
    }
    build.compile("qrecord");
}
