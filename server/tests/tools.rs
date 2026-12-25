use labdeck::tools::{self, at, fill};
use serde_json::json;

fn names(tools: &[tools::Tool]) -> Vec<&str> {
    tools.iter().map(|tool| tool.name.as_str()).collect()
}

#[test]
fn the_four_built_in_tools_load_without_a_folder() {
    let tools = tools::load(std::path::Path::new("/nonexistent/labdeck/tools"));
    assert_eq!(names(&tools), ["datadeck", "html-mcp", "sunlight", "tex-mcp"]);
    let datadeck = &tools[0];
    assert_eq!((datadeck.kind.as_str(), datadeck.open.as_str()), ("data", "/?project={id}"));
    assert_eq!(datadeck.list.as_ref().unwrap().each.as_deref(), Some("projects"));
    assert_eq!(datadeck.session.as_ref().unwrap().header, "x-datadeck-token");
    assert_eq!(datadeck.launch.as_ref().unwrap().home.as_deref(), Some("home"));
    assert_eq!(datadeck.start.as_ref().unwrap().args, ["serve"]);
    let sunlight = &tools[2];
    assert_eq!((sunlight.title.as_str(), sunlight.kind.as_str()), ("Sunlight", "reader"));
    assert!(sunlight.list.is_none());
    assert_eq!(sunlight.send.as_ref().unwrap().open, "/#/paper/{id}");
    assert_eq!(tools[1].list.as_ref().unwrap().keep, 300);
    assert_eq!(tools[3].commands, ["tex-mcp", "tex-mcp-web", "tex-web"]);
}

#[test]
fn a_users_file_replaces_a_built_in_tool_or_adds_one_and_a_broken_one_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("tex-mcp.toml"), "name = \"tex-mcp\"\nkind = \"paper\"\ncommands = [\"tex-next\"]\n").unwrap();
    std::fs::write(dir.path().join("extra.toml"), "name = \"extra\"\nkind = \"notes\"\ncommands = [\"extrad\"]\nopen = \"/home\"\n").unwrap();
    std::fs::write(dir.path().join("broken.toml"), "name = [unclosed").unwrap();
    std::fs::write(dir.path().join("nameless.toml"), "name = \"\"\nkind = \"x\"\ncommands = [\"x\"]\n").unwrap();
    std::fs::write(dir.path().join("idle.toml"), "name = \"idle\"\nkind = \"x\"\ncommands = []\n").unwrap();
    std::fs::write(dir.path().join("elsewhere.toml"), "name = \"elsewhere\"\nkind = \"x\"\ncommands = [\"x\"]\nopen = \"http://example.com/\"\n").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "not a tool").unwrap();

    let tools = tools::load(dir.path());
    assert_eq!(names(&tools), ["datadeck", "extra", "html-mcp", "sunlight", "tex-mcp"]);
    let tex = &tools[4];
    assert_eq!(tex.commands, ["tex-next"]);
    assert!(tex.list.is_none(), "the user's file replaces the built-in one whole");
    assert_eq!((tex.title.as_str(), tex.open.as_str()), ("tex-mcp", "/"), "title and address have defaults");
}

#[test]
fn fill_escapes_the_id_and_at_follows_dotted_paths() {
    assert_eq!(fill("/?artifact={id}", "my slides/1"), "/?artifact=my%20slides%2F1");
    assert_eq!(fill("/", "x"), "/");
    let value = json!({"a": {"b": [1, 2]}, "c": 3});
    assert_eq!(at(&value, "a.b"), &json!([1, 2]));
    assert_eq!(at(&value, "."), &value);
    assert_eq!(at(&value, "a.x.y"), &json!(null));
    assert_eq!(at(&value, "c.d"), &json!(null));
}

#[test]
fn the_secret_is_read_only_from_a_small_regular_file_of_its_own() {
    let datadeck = tools::load(std::path::Path::new("/nonexistent/labdeck/tools")).into_iter().find(|tool| tool.name == "datadeck").unwrap();
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join(".local/share/datadeck");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("session.json");
    std::fs::write(&file, r#"{"token": "secret"}"#).unwrap();
    assert_eq!(datadeck.secret(home.path()), "x-datadeck-token: secret\r\n");

    // A link to a file with a token, even one of the user's.
    let elsewhere = home.path().join("elsewhere.json");
    std::fs::write(&elsewhere, r#"{"token": "linked"}"#).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
    assert_eq!(datadeck.secret(home.path()), "");

    // A file too large to be one.
    std::fs::remove_file(&file).unwrap();
    std::fs::write(&file, format!(r#"{{"token": "big", "pad": "{}"}}"#, "x".repeat(64 * 1024))).unwrap();
    assert_eq!(datadeck.secret(home.path()), "");

    // A folder.
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert_eq!(datadeck.secret(home.path()), "");

    // A FIFO nobody writes to is not waited on.
    std::fs::remove_dir(&file).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&file).status().unwrap().success());
    let (sent, got) = std::sync::mpsc::channel();
    let tool = datadeck.clone();
    let at = home.path().to_path_buf();
    std::thread::spawn(move || sent.send(tool.secret(&at)).unwrap());
    let answer = got.recv_timeout(std::time::Duration::from_secs(2));
    if answer.is_err() {
        // Lets the stuck reader go before failing.
        let _ = std::fs::OpenOptions::new().write(true).open(&file);
    }
    assert_eq!(answer.as_deref(), Ok(""));
}
