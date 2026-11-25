use labdeck::tools::{self, at, fill};
use serde_json::json;

fn names(tools: &[tools::Tool]) -> Vec<&str> {
    tools.iter().map(|tool| tool.name.as_str()).collect()
}

#[test]
fn the_three_built_in_tools_load_without_a_folder() {
    let tools = tools::load(std::path::Path::new("/nonexistent/labdeck/tools"));
    assert_eq!(names(&tools), ["html-mcp", "sunlight", "tex-mcp"]);
    let sunlight = &tools[1];
    assert_eq!((sunlight.title.as_str(), sunlight.kind.as_str()), ("Sunlight", "reader"));
    assert!(sunlight.list.is_none());
    assert_eq!(sunlight.send.as_ref().unwrap().open, "/#/paper/{id}");
    assert_eq!(tools[0].list.as_ref().unwrap().keep, 300);
    assert_eq!(tools[2].commands, ["tex-mcp", "tex-mcp-web", "tex-web"]);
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
    assert_eq!(names(&tools), ["extra", "html-mcp", "sunlight", "tex-mcp"]);
    let tex = &tools[3];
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
