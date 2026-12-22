use std::sync::mpsc::{self, Receiver, TryRecvError};

//每个任务拥有独立的结果和进度通道。切图时释放接收端，旧任务无法覆盖新世界。
pub struct LoadTask<T> {
    result: Receiver<T>,
    progress: Receiver<(f32, String)>,
    current: (f32, String),
}

impl<T: Send + 'static> LoadTask<T> {
    //由后台线程生成地图或读档，线程内部可把独立的区块计算分配给工作池。
    pub fn spawn(initial: f32, stage: &str, work: impl FnOnce(&dyn Fn(f32, &str)) -> T + Send + 'static) -> Self {
        let (done, result) = mpsc::channel();
        let (stages, progress) = mpsc::channel();
        std::thread::spawn(move || {
            let value = work(&|fraction, stage| {
                let _ = stages.send((fraction, stage.to_owned()));
            });
            let _ = done.send(value);
        });
        Self { result, progress, current: (initial, stage.to_owned()) }
    }

    //不阻塞主循环，工作线程意外终止时将断开状态交给调用方。
    pub fn poll(&self) -> Result<T, TryRecvError> {
        self.result.try_recv()
    }

    //一帧内可能经过多个阶段，只显示最近一次进度。
    pub fn progress(&mut self) -> (f32, &str) {
        for stage in self.progress.try_iter() {
            self.current = stage;
        }
        (self.current.0, &self.current.1)
    }
}
