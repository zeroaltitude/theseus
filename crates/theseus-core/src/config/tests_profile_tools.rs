//! A profile's `tools` (issue 132): an allowlist of tool names; a name that is not a tool is a config error, never
//! ignored; unset is the whole set.

use super::*;

fn doc(profiles: &str) -> String {
    format!("[secrets]\nanthropic_api_key = \"env:THESEUS_TEST_KEY\"\n{profiles}")
}

#[test]
fn a_profiles_tools_load_and_unset_is_the_whole_set() {
    let (cfg, _) = Config::parse(&doc(
        "[profiles.quick]\nmodel = \"claude-haiku-5-5\"\ntools = [\"fs.read\", \"fs.list\", \"fs.grep\", \"git.diff\"]\n",
    ))
    .unwrap();
    assert_eq!(
        cfg.profile("quick").unwrap().tools.as_deref(),
        Some(&["fs.read", "fs.list", "fs.grep", "git.diff"].map(String::from)[..])
    );
    assert_eq!(cfg.profile("default").unwrap().tools, None);
    let (cfg, _) = Config::parse(&doc(
        "[profiles.none]\nmodel = \"claude-haiku-5-5\"\ntools = []\n",
    ))
    .unwrap();
    assert_eq!(cfg.profile("none").unwrap().tools.as_deref(), Some(&[][..]));
}

#[test]
fn a_name_that_is_not_a_tool_is_a_config_error() {
    let e = Config::parse(&doc(
        "[profiles.quick]\nmodel = \"claude-haiku-5-5\"\ntools = [\"fs.read\", \"fs_list\"]\n",
    ))
    .unwrap_err();
    let said = format!("{e:#}");
    assert!(
        said.contains("profiles.quick.tools names \"fs_list\", which is not a tool"),
        "{said}"
    );
    assert!(
        said.contains("fs.list"),
        "the error lists the tools: {said}"
    );
}
