// exe にアイコンを入れる（Windows の exe を作るときだけ）。
// 番号 1 にするのは、GPUI が窓とタスクバーのアイコンを exe の番号 1 のアイコンから読むため。
// アイコンの元は docs/images/logo.svg、作り方は tools/make-icon.py（CONTRIBUTING.md）

fn main() {
    println!("cargo:rerun-if-changed=assets/ludifolio.ico");
    // build.rs は組み立てる側の OS で動く。cfg(windows) は組み立てる側、CARGO_CFG_TARGET_OS は作る exe の OS
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("assets/ludifolio.ico", "1");
        // 「プロパティ」の「詳細」とタスク マネージャーに出る名前（入れないと crate の名前 ludifolio-bin が出る）
        res.set("ProductName", "Ludifolio");
        res.set("FileDescription", "Ludifolio");
        res.set("OriginalFilename", "Ludifolio.exe");
        res.compile().expect("exe にアイコンを入れられませんでした");
    }
}
