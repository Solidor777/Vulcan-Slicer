// SPDX-License-Identifier: AGPL-3.0-only

use std::sync::mpsc;

use glam::DAffine3;
use vulcan_geom::Box3;
use vulcan_graph::{Bodies, KindId, ObjectId, ParamValues};
use vulcan_task::PoolConfig;

use super::*;
use crate::Registry;
use crate::fixtures::{GeoMod, cmd, qn};

/// Shapes of a project with nothing evaluated.
struct NoShapes;

impl Shapes for NoShapes {
    fn world_box(&self, _model: ObjectId) -> Option<Box3> {
        None
    }
    fn start_frame(&self, _node: ObjectId) -> DAffine3 {
        DAffine3::IDENTITY
    }
    fn frame_before(&self, _model: ObjectId, _step: ObjectId) -> DAffine3 {
        DAffine3::IDENTITY
    }
    fn end_frame(&self, _model: ObjectId) -> DAffine3 {
        DAffine3::IDENTITY
    }
    fn passed_frame(&self, _node: ObjectId) -> DAffine3 {
        DAffine3::IDENTITY
    }
    fn kept(&self, _model: ObjectId, _step: ObjectId) -> Result<ParamValues, Message> {
        Ok(ParamValues::new())
    }
    fn bodies(&self, _model: ObjectId, _step: Option<ObjectId>) -> Result<Arc<Bodies>, Message> {
        Err(Message::new(qn("geo.refused")))
    }
}

#[test]
fn a_job_cancelled_before_it_ends_changes_nothing() {
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let mut session = Session::new(Arc::new(Registry::from_mods([&GeoMod as _]).unwrap()));
    let (start, started) = mpsc::channel::<()>();
    let (release, released) = mpsc::channel::<()>();
    let work = JobWork {
        queue: Queue::Background,
        parts: Vec::new(),
        work: Box::new(move |_progress, _task| {
            start.send(()).unwrap();
            released.recv().unwrap();
            Ok(Box::new(|context: &mut CommandContext<'_>| {
                let note = KindId::parse("geo.note").unwrap();
                context.edit(|tx| Ok(tx.insert(&note, ParamValues::new())?))?;
                Ok(())
            }) as JobFinish)
        }),
    };
    let mut jobs = Jobs::default();
    let label = Message::new(qn("geo.add_note"));
    let id = jobs.start(&pool, session.project(), cmd("geo.add_note"), label, work);

    started.recv().unwrap();
    assert!(jobs.cancel(id));
    release.send(()).unwrap();
    // The one worker takes this task only after the job's work has returned.
    pool.submit(Queue::Background, "test.after", |_| ()).wait();

    for (_, _, finish) in jobs.take_ended() {
        session
            .finish(&cmd("geo.add_note"), finish.unwrap(), &NoShapes)
            .unwrap();
    }
    assert!(session.editor().document().is_empty());
    assert!(!session.editor().can_undo());
    let states: Vec<&JobState> = jobs.iter().map(|job| &job.state).collect();
    assert_eq!(states, [&JobState::Cancelled]);
}
