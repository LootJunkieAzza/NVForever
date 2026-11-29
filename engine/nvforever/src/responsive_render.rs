//! Keep Win32 message dispatch independent of a frame still on the render thread.

use bevy::ecs::schedule::MainThreadExecutor;
use bevy::prelude::*;
use bevy::render::pipelined_rendering::{RenderAppChannels, RenderExtractApp};
use bevy::tasks::futures::check_ready;

pub(crate) fn install(app: &mut App) {
    app.insert_resource(nvf_play::script::EntryFilePump {
        interval: std::time::Duration::from_millis(20),
        service: service_sent_messages,
    });
    let Some(extract) = app.get_sub_app_mut(RenderExtractApp) else { return };
    let Some(mut blocking_extract) = extract.take_extract() else { return };
    extract.set_extract(move |world, extract_world| {
        if poll_renderer(world) {
            extract_when_ready(world);
        } else {
            blocking_extract(world, extract_world);
        }
    });
}

pub(crate) fn service_sent_messages() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MSG, PeekMessageW, PM_NOREMOVE};

    let mut message = MSG::default();
    // SAFETY: the script system runs on the window's thread. PeekMessageW dispatches
    // sent messages such as WM_NULL. Leave queued input and redraws to winit, which
    // is already inside this event-loop callback.
    unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
}

/// [design] Simulation is held during the cover, and the start menu can be kept
/// responsive before its scripts and first frames finish. Active gameplay keeps the
/// same pacing as Bevy's normal pipelined renderer.
fn poll_renderer(world: &World) -> bool {
    world.get_resource::<nvf_play::loading::Loading>().is_some_and(|load| load.unseen_frames())
        || world.get_resource::<crate::pipeline_gate::PipelineGate>().is_some_and(|gate| gate.frames() < 4 || gate.screen_busy() != 0)
        || (world.get_resource::<crate::Args>().is_some_and(|args| args.menu)
            && world.get_resource::<nvf_play::script::ScriptState>().is_some_and(|script| script.loading()))
}

fn extract_when_ready(world: &mut World) {
    // The render thread can request main-thread work. Service its executor as the
    // normal extraction does, then give winit another turn when the renderer is busy.
    if let Some(ticker) = world.resource::<MainThreadExecutor>().0.ticker() {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(4) && ticker.try_tick() {}
    }
    world.resource_scope(|world, mut channels: Mut<RenderAppChannels>| {
        let available = {
            let mut receive = std::pin::pin!(channels.recv());
            check_ready(&mut receive)
        };
        match available {
            Some(Some(mut render_app)) => {
                render_app.extract(world);
                channels.send_blocking(render_app);
            }
            Some(None) => {
                world.write_message(AppExit::error());
            }
            None => {}
        }
    });
}
