#[test]
fn version_flag_prints_name_and_version() {
    let exe = env!("CARGO_BIN_EXE_display-rig");
    let output = std::process::Command::new(exe)
        .arg("--version")
        .output()
        .expect("failed to run display-rig --version");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("display-rig"));
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));
}
