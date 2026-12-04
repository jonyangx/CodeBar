use std::sync::Mutex;

use codebar::config::ServerConfig;
use codebar::server::mobile::MobileServer;
use jni::objects::{JClass, JString};
use jni::sys::{jint, jstring};
use jni::JNIEnv;
use tokio::runtime::{Builder, Runtime};

#[cfg(target_os = "android")]
const INDEX_HTML: &str = include_str!("../../.generated/web/index.html");
// Allow host builds to verify JNI without the Android packaging task.
#[cfg(not(target_os = "android"))]
const INDEX_HTML: &str = "<!doctype html><title>CodeBar test fixture</title>";

struct RunningServer {
    server: MobileServer,
    runtime: Runtime,
}

static RUNNING: Mutex<Option<RunningServer>> = Mutex::new(None);

fn start(port: jint, hook_token: &str, ui_token: &str) -> Result<String, String> {
    let port = u16::try_from(port)
        .ok()
        .filter(|&port| port != 0)
        .ok_or_else(|| "Hook port must be between 1 and 65535".to_string())?;
    let mut running = RUNNING
        .lock()
        .map_err(|_| "CodeBar service state is unavailable")?;
    if running.is_some() {
        return Err("CodeBar is already running".into());
    }

    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|err| format!("Could not start the CodeBar runtime: {err}"))?;
    let config = ServerConfig {
        port,
        ..ServerConfig::default()
    };
    let server = runtime
        .block_on(MobileServer::bind(config, hook_token, ui_token, INDEX_HTML))
        .map_err(|err| err.to_string())?;
    let port = server.ui_port();
    *running = Some(RunningServer { server, runtime });
    Ok(port.to_string())
}

fn stop() -> Result<String, String> {
    let mut running = RUNNING
        .lock()
        .map_err(|_| "CodeBar service state is unavailable")?;
    if let Some(RunningServer { server, runtime }) = running.take() {
        // Retain the mutex until both listeners and their runtime have stopped.
        runtime
            .block_on(server.stop())
            .map_err(|err| format!("Could not stop CodeBar: {err}"))?;
    }
    Ok(String::new())
}

fn start_from_java(
    env: &mut JNIEnv<'_>,
    port: jint,
    hook_token: JString<'_>,
    ui_token: JString<'_>,
) -> Result<String, String> {
    let hook_token: String = env
        .get_string(&hook_token)
        .map_err(|_| "Could not read the Hook token")?
        .into();
    let ui_token: String = env
        .get_string(&ui_token)
        .map_err(|_| "Could not read the local UI token")?
        .into();
    start(port, &hook_token, &ui_token)
}

fn java_result(env: &mut JNIEnv<'_>, result: Result<String, String>) -> jstring {
    let text = match result {
        Ok(text) => text,
        Err(error) => text_for_java_error(env, error),
    };
    match env.new_string(text) {
        Ok(value) => value.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

fn text_for_java_error(env: &mut JNIEnv<'_>, error: String) -> String {
    // A JNI argument conversion error can leave an exception pending. The
    // interface reports ordinary failures through the returned string.
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    error
}

#[no_mangle]
pub extern "system" fn Java_io_codebar_android_NativeCodeBar_nativeStart(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    port: jint,
    hook_token: JString<'_>,
    ui_token: JString<'_>,
) -> jstring {
    let result = start_from_java(&mut env, port, hook_token, ui_token);
    java_result(&mut env, result)
}

#[no_mangle]
pub extern "system" fn Java_io_codebar_android_NativeCodeBar_nativeStop(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    java_result(&mut env, stop())
}
