#[test]
fn command_boundary() {
    let status = std::process::Command::new("python3")
        .args([
            "-I",
            "tests/commands.py",
            env!("CARGO_BIN_EXE_pefleet-dashboard"),
        ])
        .status()
        .expect("the integration tests require Python 3");
    assert!(status.success());
}
