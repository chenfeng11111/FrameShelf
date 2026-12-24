//! 专用工作线程：独占 `rusqlite::Connection`，所有操作经通道串行执行。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{self, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::error::Error;
use crate::error::Result;
use crate::store::schema;

type Job = Box<dyn FnOnce(&mut Connection) + Send + 'static>;

/// 有界任务队列容量：写操作仍串行执行，但排队的任务数量有上限，退出的 UI 后台任务
/// 不会无限堆积 Job 占用内存。
const WORKER_QUEUE_CAPACITY: usize = 256;

enum Message {
    Run(Job),
    Shutdown,
}

/// 独占一个 SQLite 连接的工作线程句柄。
pub(crate) struct Worker {
    sender: Mutex<SyncSender<Message>>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl Worker {
    /// 启动工作线程；线程内打开连接、设置 PRAGMA（WAL + 外键 + 5 秒忙等待）并初始化 schema。
    pub(crate) fn spawn(database_path: PathBuf) -> Result<Self> {
        let (sender, receiver) = mpsc::sync_channel::<Message>(WORKER_QUEUE_CAPACITY);
        let (ready_sender, ready_receiver) = mpsc::channel::<Result<()>>();

        let join = thread::Builder::new()
            .name("frameshelf-store".to_string())
            .spawn(move || {
                let opened = open_connection(&database_path);
                let mut connection = match opened {
                    Ok(connection) => {
                        let _ = ready_sender.send(Ok(()));
                        connection
                    }
                    Err(error) => {
                        let _ = ready_sender.send(Err(error));
                        return;
                    }
                };

                while let Ok(message) = receiver.recv() {
                    match message {
                        Message::Run(job) => {
                            // 兜底：即使消息闭包本身 panic 也不让工作线程退出。
                            let _ = catch_unwind(AssertUnwindSafe(|| job(&mut connection)));
                        }
                        Message::Shutdown => break,
                    }
                }
            })?;

        match ready_receiver.recv() {
            Ok(Ok(())) => Ok(Self {
                sender: Mutex::new(sender),
                join: Mutex::new(Some(join)),
            }),
            Ok(Err(error)) => {
                let _ = join.join();
                Err(error)
            }
            Err(_) => {
                let _ = join.join();
                Err(Error::Other(
                    "store worker exited during initialization".to_string(),
                ))
            }
        }
    }

    /// 在当前工作线程上串行执行 `job` 并阻塞等待结果。
    ///
    /// `job` 发生 panic 时工作线程保持存活，panic 信息作为 [`Error::Other`] 回传给调用方；
    /// 否则结果通道会随 panic 一起断开，调用方只能看到一句与原因无关的 "store worker is closed"。
    pub(crate) fn run<T, F>(&self, job: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        let (result_sender, result_receiver) = mpsc::channel::<Result<T>>();
        let message = Message::Run(Box::new(move |connection| {
            let result = match catch_unwind(AssertUnwindSafe(|| job(connection))) {
                Ok(result) => result,
                Err(payload) => Err(Error::Other(format!(
                    "store worker job panicked: {}",
                    panic_payload_text(payload.as_ref())
                ))),
            };
            let _ = result_sender.send(result);
        }));

        {
            let sender = self
                .sender
                .lock()
                .map_err(|_| Error::Other("store worker lock poisoned".to_string()))?;
            sender
                .send(message)
                .map_err(|_| Error::Other("store worker is closed".to_string()))?;
        }

        result_receiver
            .recv()
            .map_err(|_| Error::Other("store worker is closed".to_string()))?
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Ok(sender) = self.sender.lock() {
            let _ = sender.send(Message::Shutdown);
        }

        if let Ok(mut join) = self.join.lock()
            && let Some(handle) = join.take()
        {
            let _ = handle.join();
        }
    }
}

/// 提取 panic 载荷里的文本，供错误信息回传。
fn panic_payload_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic payload".to_string()
    }
}

/// 打开连接：`ReadWriteCreate`、禁用连接池（单连接）、5 秒忙等待、每连接开启外键、WAL 模式。
fn open_connection(database_path: &PathBuf) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE;
    let mut connection = Connection::open_with_flags(database_path, flags)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    connection.execute_batch("PRAGMA foreign_keys = ON;")?;
    connection.execute_batch("PRAGMA journal_mode = WAL;")?;
    schema::initialize(&mut connection)?;
    Ok(connection)
}
