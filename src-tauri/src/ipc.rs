//! What a command's generated code calls: `#[tauri::command(root = "crate")]` makes it look here instead of in `tauri`.
//!
//! In a release build Tauri starts each async command as a task of its own type, so every one of them carried its own
//! copy of Tauri's and tokio's code for running a task. Here the command is boxed first and they all share one copy, as
//! Tauri does itself in debug builds. A command written without the `root` doesn't compile: its handler is typed for
//! Tauri's own `Invoke`.

use std::{future::Future, pin::Pin};

pub use tauri::ipc::{CommandArg, CommandItem};
use tauri::ipc::{InvokeError, InvokeMessage, InvokeResolver, InvokeResponseBody};
use tauri::utils::acl::resolved::ResolvedCommand;

pub struct Invoke {
    pub message: InvokeMessage,
    pub resolver: Resolver,
    pub acl: Option<Vec<ResolvedCommand>>,
}

impl From<tauri::ipc::Invoke> for Invoke {
    fn from(i: tauri::ipc::Invoke) -> Self {
        Self { message: i.message, resolver: Resolver(i.resolver), acl: i.acl }
    }
}

pub struct Resolver(InvokeResolver);

impl Resolver {
    pub fn respond_async_serialized(
        self,
        task: impl Future<Output = Result<InvokeResponseBody, InvokeError>> + Send + 'static,
    ) {
        let task: Pin<Box<dyn Future<Output = _> + Send>> = Box::pin(task);
        self.0.respond_async_serialized(task)
    }

    pub fn invoke_error(self, error: InvokeError) {
        self.0.invoke_error(error)
    }
}

/// How the generated code tells a `Result` from a plain value. The async half is Tauri's; the sync half is written out
/// because Tauri's takes its own resolver.
pub mod private {
    use super::Resolver;
    pub use tauri::ipc::private::{FutureKind, ResultFutureKind};
    use tauri::ipc::{private, InvokeError, IpcResponse};

    pub struct ResponseTag;
    pub trait ResponseKind {
        fn blocking_kind(&self) -> ResponseTag {
            ResponseTag
        }
    }
    impl<T: IpcResponse> ResponseKind for &T {}
    impl ResponseTag {
        pub fn block<T: IpcResponse>(self, value: T, resolver: Resolver) {
            private::ResponseTag.block(value, resolver.0)
        }
    }

    pub struct ResultTag;
    pub trait ResultKind {
        fn blocking_kind(&self) -> ResultTag {
            ResultTag
        }
    }
    impl<T: IpcResponse, E: Into<InvokeError>> ResultKind for Result<T, E> {}
    impl ResultTag {
        pub fn block<T: IpcResponse, E: Into<InvokeError>>(self, value: Result<T, E>, resolver: Resolver) {
            private::ResultTag.block(value, resolver.0)
        }
    }
}
