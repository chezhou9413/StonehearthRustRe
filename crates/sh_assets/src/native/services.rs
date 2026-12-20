use crate::i18n as lang;
use super::{Hook, abi::*};
use crate::logger::{self, LogLevel};
use std::ffi::c_void;

//保留调用原本的能力。即使数值补丁没有世界权限，也能写入统一日志。
struct Services<'a> {
    id: &'a str,
    context: *mut c_void,
    service: Option<Service>,
    read: Option<ReadText>,
}

//仅在 DLL 回调期间借用宿主，调用结束后不再保留上下文。
pub(super) fn invoke(hook: &Hook, frame: &mut Call<'_>) -> i32 {
    let mut host = Services { id: &hook.def.id, context: frame.context, service: frame.service, read: frame.read };
    frame.context = std::ptr::from_mut(&mut host).cast();
    frame.service = Some(request);
    if host.read.is_some() { frame.read = Some(read); }
    unsafe { (hook.handler)(frame) }
}

//记录来源使用绑定表，忽略 DLL 提交的身份。
unsafe extern "C" fn request(ctx: *mut c_void, op: u32, a: Text<'_>, b: Text<'_>, n: i64) -> i64 {
    let host = unsafe { &*ctx.cast::<Services>() };
    if op != LOG {
        let Some(send) = host.service else { return INVALID };
        return unsafe { send(host.context, op, a, b, n) };
    }
    let level = match n {
        LOG_INFO => LogLevel::Info,
        LOG_WARN => LogLevel::Warn,
        LOG_ERROR => LogLevel::Error,
        LOG_DEBUG => LogLevel::Debug,
        _ => return INVALID,
    };
    let Some(message) = (unsafe { a.read() }) else { return INVALID };
    logger::native(level, host.id, &lang::resolve_text(message));
    1
}

//保持原回调对文本查询的访问范围和缓冲区约定。
unsafe extern "C" fn read(ctx: *mut c_void, key: Text<'_>, dest: *mut u8, cap: usize) -> usize {
    let host = unsafe { &*ctx.cast::<Services>() };
    unsafe { host.read.unwrap()(host.context, key, dest, cap) }
}
