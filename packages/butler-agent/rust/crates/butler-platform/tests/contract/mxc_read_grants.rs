//! Permission-preserving rule reduction, under the existing security contract.
use super::*;

pub(super) fn verify() {
    let mut p = plan();
    p.tools.readonly = [
        r"C:\Tools\bin",
        r"C:\Tools",
        r"C:\Tools",
        r"C:\ToolsOther",
        r"C:\Windows\System32",
    ]
    .map(path)
    .to_vec();
    p.tools.path = [r"C:\Tools\bin", r"C:\ToolsOther"].map(path).to_vec();
    let result = p
        .build(&invocation(&[]), 'L', 1500, &command_scratch())
        .unwrap();
    assert_eq!(
        result["filesystem"]["readonlyPaths"],
        serde_json::json!([
            "c:\\tools",
            "c:\\toolsother",
            "c:\\windows",
            "c:\\work\\project\\.git",
            "c:\\work\\project\\sub\\.git"
        ])
    );
    // The project remains writable; its .git boundaries must survive.
    assert_eq!(
        result["filesystem"]["readwritePaths"][0],
        "c:\\work\\project"
    );
    let ordinary = plan()
        .build(&invocation(&[]), 'L', 1500, &command_scratch())
        .unwrap();
    assert_eq!(
        result["filesystem"]["deniedPaths"],
        ordinary["filesystem"]["deniedPaths"]
    );
    assert!(
        result["process"]["env"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| {
                entry
                    .as_str()
                    .is_some_and(|entry| entry.ends_with(";c:\\tools\\bin;c:\\toolsother"))
            })
    );
    for ancestor in [r"C:\work", r"C:\Users\person"] {
        let mut invalid = plan();
        invalid.tools.readonly.push(path(ancestor));
        assert!(
            invalid
                .build(&invocation(&[]), 'L', 1500, &command_scratch())
                .is_err()
        );
    }
    // Invalid grants remain invalid even if an ancestor could subsume them.
    p.tools
        .readonly
        .push(path(r"C:\work\project\sub\.env\child"));
    assert!(
        p.build(&invocation(&[]), 'L', 1500, &command_scratch())
            .is_err()
    );
    read_only_plan();
}

/// An observation plan reads its roots and writes only its command temp.
fn read_only_plan() {
    let mut p = plan();
    p.read_only = true;
    p.extra = vec![path(r"C:\work\other")];
    let result = p
        .build(&invocation(&[]), 'L', 1500, &command_scratch())
        .unwrap();
    let paths = |field: &str| result["filesystem"][field].as_array().unwrap().clone();
    assert_eq!(
        paths("readwritePaths"),
        [serde_json::to_value(command_scratch()).unwrap()],
        "{result}"
    );
    for root in [r"c:\work\project", r"c:\work\other"] {
        assert!(
            paths("readonlyPaths").iter().any(|path| path == root),
            "{result}"
        );
    }
    assert!(
        paths("deniedPaths")
            .iter()
            .any(|path| path == r"c:\work\project\sub\.env"),
        "{result}"
    );
}
