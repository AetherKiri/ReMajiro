use engine::{PresentedScene, RenderFrame, Renderer, RuntimeCpuTimings};
use std::{
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread::{self, JoinHandle},
};

struct Submission {
    frame: RenderFrame,
    timings: RuntimeCpuTimings,
    pixels: Vec<u8>,
}

/// The offscreen GPU and its readback belong to one worker. Aether reads the
/// last completed image while Metal processes the next native display update.
pub struct Presentation {
    sender: Option<Sender<Submission>>,
    completed: Receiver<Result<Vec<u8>, String>>,
    worker: Option<JoinHandle<()>>,
    last_scene: PresentedScene,
    front: Vec<u8>,
    spare: Option<Vec<u8>>,
}

impl Presentation {
    pub fn open(width: u32, height: u32) -> Result<Self, String> {
        let (sender, work) = mpsc::channel::<Submission>();
        let (finish, completed) = mpsc::channel();
        let (started, ready) = mpsc::sync_channel(1);
        let worker = thread::Builder::new()
            .name("Majiro presentation".into())
            .spawn(move || {
                let mut renderer = match Renderer::offscreen(width, height) {
                    Ok(renderer) => renderer,
                    Err(error) => {
                        let _ = started.send(Err(error));
                        return;
                    }
                };
                if started.send(Ok(())).is_err() {
                    return;
                }
                for mut submission in work {
                    renderer.record_runtime_cpu(submission.timings);
                    renderer.submit_frame(submission.frame);
                    renderer.draw_frame();
                    let result = renderer
                        .read_rgba(&mut submission.pixels)
                        .map(|()| submission.pixels);
                    if finish.send(result).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        ready.recv().map_err(|e| e.to_string())??;
        let size = width as usize * height as usize * 4;
        let mut front = vec![0; size];
        for pixel in front.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        Ok(Self {
            sender: Some(sender),
            completed,
            worker: Some(worker),
            last_scene: PresentedScene::default(),
            front,
            spare: Some(vec![0; size]),
        })
    }

    pub fn poll(&mut self, serial: &mut u64) -> Result<bool, String> {
        if self.spare.is_some() {
            return Ok(true);
        }
        match self.completed.try_recv() {
            Ok(result) => {
                self.spare = Some(std::mem::replace(&mut self.front, result?));
                *serial = serial.wrapping_add(1).max(1);
                Ok(true)
            }
            Err(TryRecvError::Empty) => Ok(false),
            Err(TryRecvError::Disconnected) => Err("Majiro presentation worker stopped".into()),
        }
    }

    pub fn submit(&mut self, frame: RenderFrame, timings: RuntimeCpuTimings) -> Result<(), String> {
        if self.last_scene.update(&frame) {
            let pixels = self
                .spare
                .take()
                .ok_or("previous Majiro frame still in flight")?;
            self.sender
                .as_ref()
                .ok_or("Majiro presentation stopped")?
                .send(Submission {
                    frame,
                    timings,
                    pixels,
                })
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn read(&self, out: &mut [u8]) -> Result<(), String> {
        out.get_mut(..self.front.len())
            .ok_or("Majiro frame buffer is too small")?
            .copy_from_slice(&self.front);
        Ok(())
    }
}

impl Drop for Presentation {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
