/// Folders an approval card offers to keep allowing. Host-derived card data:
/// never part of the operation's input, identity or conversation permission.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FolderOffer {
    /// The rule that '항상 허용' / '이 대화에서 계속 허용' saves:
    /// `read_folder`, `write_folder` or `command_folder`.
    pub kind: String,
    pub folders: Vec<String>,
    /// Folders a command card offers to read in, saved as `read_folder`.
    #[serde(default)]
    pub read_folders: Vec<String>,
}
