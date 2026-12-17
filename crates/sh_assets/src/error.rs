use std::path::PathBuf;
use thiserror::Error;

// 资产与 Mod 加载阶段的统一错误类型
#[derive(Debug, Error)]
pub enum AssetError {
    #[error("玩法定义加载失败，{0}")]
    Definition(String),
    #[error("挂载外部资源失败，{0}")]
    Mount(String),
    #[error("事件节点的编号、前置关系或选项引用无效: {0}")]
    InvalidEvent(String),
    #[error("IO 错误 ({path}): {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("读取 ZIP 归档失败 ({archive}): {source}")]
    Zip {
        archive: PathBuf,
        #[source]
        source: zip::result::ZipError,
    },

    #[error("JSON 解析失败 ({uri}): {source}")]
    Json {
        uri: String,
        #[source]
        source: serde_json::Error,
    },

    #[error("未找到资产路径: {0}")]
    NotFound(String),

    #[error("无效的 Mod 目录: {0}")]
    InvalidModsDir(PathBuf),

    #[error("无效的 QB 模型数据 ({path}): {reason}")]
    InvalidQb { path: String, reason: String },

    #[error("无效的颜色字符串: {0}")]
    InvalidColor(String),
}

pub type Result<T> = std::result::Result<T, AssetError>;
