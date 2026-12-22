use crate::error::{AssetError, Result};
use crate::i18n as lang;
use ironvoxel::model::{self, QbError};
pub use ironvoxel::model::{QbMatrix, QbModel};

//为引擎的模型读取错误附加实际资源路径。
pub fn parse_qb(path: &str, data: &[u8]) -> Result<QbModel> {
    model::parse_qb(data).map_err(|error| AssetError::InvalidQb {
        path: path.to_string(),
        reason: lang::tr(match error {
            QbError::Size => "assets.qb.matrix_size_spill",
            QbError::Truncated => "assets.qb.unexpected_early_end_file",
        }).to_string(),
    })
}
