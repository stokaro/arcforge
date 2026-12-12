use super::*;

#[test]
fn create_cab_writes_stored_files_without_a_tool_on_path() {
    let fixture = Fixture::new();
    let input = fixture.0.join("Notes.txt");
    let data = b"cabinet contents\n".repeat(4_000);
    fs::write(&input, &data).unwrap();
    let cabinet = fixture.0.join("Notes.cab");
    let output = success(
        Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
            .args(["create", "--format", "cab", "--json", "--output"])
            .arg(&cabinet)
            .arg("--")
            .arg(&input)
            .env("PATH", "")
            .output()
            .unwrap(),
    );
    assert_eq!(output["data"]["report"]["format"], "cab");
    assert_eq!(output["data"]["report"]["files"], 1);
    let extraction = fixture.0.join("extracted");
    success(extract(&cabinet, &extraction, &[]));
    assert_eq!(fs::read(extraction.join("Notes.txt")).unwrap(), data);
    assert_eq!(fs::read(input).unwrap(), data);
}
