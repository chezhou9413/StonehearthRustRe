use ironvoxel_audio::{DecodeError, OggVoice};
use sh_assets::i18n as lang;
use std::sync::Arc;

//由游戏词典提供音频资源诊断。
fn message(error: DecodeError) -> String {
    match error {
        DecodeError::Container(e) => lang::trf("client.audio.detect_ogg_container_failed", &[format_args!("{e}")]),
        DecodeError::MissingTrack => lang::tr("client.audio.vorbis_track_missing_ogg_file").into(),
        DecodeError::Decoder(e) => lang::trf("client.audio.failed_create_vorbis_decoder", &[format_args!("{e}")]),
        DecodeError::Empty => lang::tr("client.audio.ogg_track_effective_audio_sampling").into(),
        DecodeError::Packet(e) => lang::trf("client.audio.failed_read_ogg_tracks", &[format_args!("{e}")]),
        DecodeError::SampleFormat => lang::tr("client.audio.vorbis_output_sampled_floating_point").into(),
        DecodeError::Corrupt(reason) => lang::trf("client.audio.skip_corrupt_vorbis_package", &[format_args!("{reason}")]),
        DecodeError::Decode(e) => lang::trf("client.audio.vorbis_decoded_aborted", &[format_args!("{e}")]),
    }
}

//流式音乐和预解码短音共用同一条解码路径。
pub(super) fn open(bytes: Arc<[u8]>) -> Result<OggVoice, String> {
    OggVoice::new(bytes, |e| log::warn!("{}", message(e))).map_err(message)
}
