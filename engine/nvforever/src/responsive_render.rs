//! Keep the Windows event loop responsive without skipping Bevy extraction.

use bevy::ecs::schedule::MainThreadExecutor;
use bevy::prelude::*;
use bevy::render::pipelined_rendering::{RenderAppChannels, RenderExtractApp};
use bevy::winit::WinitUpdateGate;
use nvf_play::loading::{Loading, ResponsiveLoading, StartCover};

#[derive(Resource, Default)]
struct RenderWaitThrough(u64);

pub(crate) fn install(app: &mut App) {
    if let Some(render) = app.get_sub_app_mut(bevy::render::RenderApp) {
        render.insert_resource(bevy::core_pipeline::upscaling::DeferWindowBlitPipeline);
    }
    let Some(extract) = app.get_sub_app_mut(RenderExtractApp) else { return };
    let Some(mut extract_frame) = extract.take_extract() else { return };
    extract.set_extract(move |world, extract_world| {
        extract_frame(world, extract_world);
        world.resource_mut::<ResponsiveLoading>().submitted_frame();
    });
    app.insert_resource(WinitUpdateGate(update_ready)).init_resource::<RenderWaitThrough>();
    app.insert_resource(nvf_play::script::EntryFilePump {
        interval: std::time::Duration::from_millis(20),
        service: service_sent_messages,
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

/// [design] While loading, defer the whole tick until its extraction can run.
/// Let winit dispatch messages in between attempts. In play, preserve overlap.
pub(crate) fn update_ready(world: &mut World) -> bool {
    if let Some(ready) = crate::handoff::loading_close_ready(world) {
        // The close path exits after Last and before extraction.
        return ready;
    }
    let Some(channels) = world.get_resource::<RenderAppChannels>() else { return true };
    let available = channels.ready_to_receive();
    let loading = world.get_resource::<Loading>().is_some_and(Loading::unseen_frames)
        || world.contains_resource::<StartCover>()
        || world.contains_resource::<crate::handoff::Hidden>()
        || world.get_resource::<crate::handoff::Handoff>().is_some_and(crate::handoff::Handoff::leaving)
        || world.get_resource::<crate::pipeline_gate::PipelineGate>().is_some_and(|gate| gate.frames() < 4)
        || world.get_resource::<nvf_play::script::ScriptState>().is_some_and(|script| script.loading());
    if loading {
        // Keep servicing winit through the first uncovered frame too. That frame
        // can still be working through GPU uploads and pipelines queued in loading.
        let through = world.resource::<ResponsiveLoading>().next_frame() + 1;
        world.resource_mut::<RenderWaitThrough>().0 = through;
    }
    match available {
        Some(true) => {
            world.resource_mut::<ResponsiveLoading>().returned_frame();
            return true;
        }
        None => return true, // Bevy's extraction reports the disconnected renderer.
        Some(false) => {}
    }
    if world.resource::<ResponsiveLoading>().completed(world.resource::<RenderWaitThrough>().0) {
        return true;
    }
    crate::handoff::reveal_overdue(world);
    if let Some(ticker) = world.resource::<MainThreadExecutor>().0.ticker() {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_millis(4) && ticker.try_tick() {}
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::app::SubApp;
    use bevy::ecs::message::MessageCursor;
    use bevy::ecs::schedule::ScheduleLabel;
    use bevy::render::{RenderApp, pipelined_rendering::PipelinedRenderingPlugin};
    use std::sync::{Mutex, mpsc};
    use std::time::{Duration, Instant};

    #[derive(Component)]
    struct Extracted;
    #[derive(Asset, TypePath)]
    struct TestAsset;
    #[derive(Resource, Default)]
    struct FixedTicks(u32);

    #[test]
    fn renderer_delay_keeps_main_and_fixed_changes_paired_with_extraction() {
        let (entered, held) = mpsc::sync_channel(1);
        let (release, wait) = mpsc::channel();
        let (extracted, read) = mpsc::channel();
        let mut wait = Mutex::new(Some(wait));
        let mut render = SubApp::new();
        render.update_schedule = Some(Update.intern());
        render.add_systems(Update, move || {
            if let Some(wait) = wait.get_mut().unwrap().take() {
                entered.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(5)).unwrap();
            }
        });
        let mut asset_events = MessageCursor::<AssetEvent<TestAsset>>::default();
        render.set_extract(move |world, _| {
            let events: Vec<_> = asset_events.read(world.resource::<Messages<AssetEvent<TestAsset>>>()).copied().collect();
            let removals: Vec<_> = world.removed::<Extracted>().collect();
            extracted.send((events, removals)).unwrap();
        });
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_resource::<ResponsiveLoading>()
            .init_resource::<FixedTicks>()
            .init_asset::<TestAsset>()
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(Duration::from_millis(64)))
            .insert_resource(StartCover);
        app.insert_sub_app(RenderApp, render);
        app.add_plugins(PipelinedRenderingPlugin)
            .add_systems(FixedUpdate, |mut ticks: ResMut<FixedTicks>| ticks.0 += 1);
        install(&mut app);
        let gate = app.world().resource::<WinitUpdateGate>().0;
        app.finish();
        app.cleanup();

        let entity = app.world_mut().spawn(Extracted).id();
        let old = app.world_mut().resource_mut::<Assets<TestAsset>>().add(TestAsset);
        assert!(gate(app.world_mut()));
        app.update();
        held.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(read.try_recv().unwrap().0.contains(&AssetEvent::Added { id: old.id() }));
        let before = app.world().resource::<FixedTicks>().0;

        let new = app.world_mut().resource_mut::<Assets<TestAsset>>().add(TestAsset);
        app.world_mut().resource_mut::<Assets<TestAsset>>().remove(old.id());
        app.world_mut().entity_mut(entity).remove::<Extracted>();
        for _ in 0..8 {
            assert!(!gate(app.world_mut()), "cannot start a main or fixed tick during a held render frame");
        }
        assert_eq!(app.world().resource::<FixedTicks>().0, before);
        assert!(read.try_recv().is_err());

        release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !gate(app.world_mut()) {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        app.update();
        assert!(app.world().resource::<FixedTicks>().0 > before + 1);
        let (events, removals) = read.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(events.contains(&AssetEvent::Added { id: new.id() }));
        assert!(events.contains(&AssetEvent::Removed { id: old.id() }));
        assert_eq!(removals, [entity]);
    }
}
