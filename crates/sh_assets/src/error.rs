use crate::i18n as lang;
use std::path::PathBuf;
use thiserror::Error;

// 资产与 Mod 加载阶段的统一错误类型
#[derive(Debug, Error)]
pub enum AssetError {
    #[error("{}", lang::trf("assets.error.play_definition_load_failed", &[format_args!("{}", .0)]))]
    Definition(String),
    #[error("{}", lang::trf("assets.error.failed_mount_external_resources", &[format_args!("{}", .0)]))]
    Mount(String),
    #[error("{}", lang::trf("assets.error.invalid_event_node_prerelation_option", &[format_args!("{}", .0)]))]
    InvalidEvent(String),
    #[error("{}", lang::trf("assets.error.io_error", &[format_args!("{}", .path.display()), format_args!("{}", .source)]))]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("{}", lang::trf("assets.error.failed_read_zip_archive", &[format_args!("{}", .archive.display()), format_args!("{}", .source)]))]
    Zip {
        archive: PathBuf,
        #[source]
        source: zip::result::ZipError,
    },

    #[error("{}", lang::trf("assets.error.json_parsing_failed", &[format_args!("{}", .uri), format_args!("{}", .source)]))]
    Json {
        uri: String,
        #[source]
        source: serde_json::Error,
    },

    #[error("{}", lang::trf("assets.error.asset_path_found", &[format_args!("{}", .0)]))]
    NotFound(String),

    #[error("{}", lang::trf("assets.error.invalid_mod_directory", &[format_args!("{}", .0.display())]))]
    InvalidModsDir(PathBuf),

    #[error("{}", lang::trf("assets.error.invalid_qb_model_data", &[format_args!("{}", .path), format_args!("{}", .reason)]))]
    InvalidQb { path: String, reason: String },

    #[error("{}", lang::trf("assets.error.invalid_colour_string", &[format_args!("{}", .0)]))]
    InvalidColor(String),
}

pub type Result<T> = std::result::Result<T, AssetError>;
