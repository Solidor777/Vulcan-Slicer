// SPDX-License-Identifier: AGPL-3.0-only

use std::collections::BTreeSet;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use glam::DAffine3;
use vulcan_geom::Box3;
use vulcan_graph::eval::ShapeKey;
use vulcan_graph::{Bodies, BodyPart, KindId, ObjectId, ParamValues, Supports};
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
    fn shape_key(&self, _model: ObjectId) -> Option<ShapeKey> {
        None
    }
    fn bodies(&self, _model: ObjectId, _step: Option<ObjectId>) -> Result<Arc<Bodies>, Message> {
        Err(Message::new(qn("geo.refused")))
    }
    fn parts(&self, _model: ObjectId, _step: Option<ObjectId>) -> Result<Vec<BodyPart>, Message> {
        Err(Message::new(qn("geo.refused")))
    }
    fn supports(
        &self,
        _model: ObjectId,
        _step: Option<ObjectId>,
    ) -> Result<Option<Supports>, Message> {
        Err(Message::new(qn("geo.refused")))
    }
    fn tools(&self) -> BTreeSet<ObjectId> {
        BTreeSet::new()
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
        kind: JobKind::Edit,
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

    for (_, _, _, finish) in jobs.take_ended(&pool, false) {
        session
            .finish(&cmd("geo.add_note"), finish.unwrap(), &NoShapes)
            .unwrap();
    }
    assert!(session.editor().document().objects().next().is_none());
    assert!(!session.editor().can_undo());
    let states: Vec<&JobState> = jobs.iter().map(|job| &job.state).collect();
    assert_eq!(states, [&JobState::Cancelled]);
}

#[test]
fn a_save_waits_until_the_save_before_it_has_stopped_writing() {
    let pool = Pool::new(PoolConfig {
        workers: 2,
        screen_workers: 0,
    });
    let (wrote, written) = mpsc::channel();
    let save = |name: &'static str, held: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>| {
        let wrote = wrote.clone();
        JobWork {
            kind: JobKind::Save,
            queue: Queue::Background,
            parts: Vec::new(),
            work: Box::new(move |_progress, _task| {
                if let Some((start, released)) = held {
                    start.send(()).unwrap();
                    released.recv().unwrap();
                }
                wrote.send(name).unwrap();
                Ok(Box::new(|_: &mut CommandContext<'_>| Ok(())) as JobFinish)
            }),
        }
    };
    let (start_first, started) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let mut jobs = Jobs::default();
    let start = |jobs: &mut Jobs, work| {
        let label = Message::new(qn("geo.add_note"));
        jobs.start(&pool, 1, cmd("geo.add_note"), label, work)
    };
    let first = start(&mut jobs, save("first", Some((start_first, released))));
    start(&mut jobs, save("second", None));
    started.recv().unwrap();
    // Cancelled while it writes, the first save still holds the second one back.
    assert!(jobs.cancel(first));
    jobs.take_ended(&pool, false);
    assert!(written.recv_timeout(Duration::from_millis(200)).is_err());

    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(300);
    while jobs.iter().any(|job| job.state == JobState::Running) {
        assert!(Instant::now() < deadline, "the second save did not run");
        jobs.take_ended(&pool, false);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(written.try_iter().collect::<Vec<_>>(), ["first", "second"]);
}

#[test]
fn every_job_of_a_large_batch_is_listed_when_it_is_taken() {
    let pool = Pool::new(PoolConfig {
        workers: 1,
        screen_workers: 0,
    });
    let mut jobs = Jobs::default();
    for _ in 0..ENDED_KEPT + 10 {
        let work = JobWork {
            kind: JobKind::Edit,
            queue: Queue::Background,
            parts: Vec::new(),
            work: Box::new(|_progress, _task| {
                Ok(Box::new(|_: &mut CommandContext<'_>| Ok(())) as JobFinish)
            }),
        };
        let label = Message::new(qn("geo.add_note"));
        jobs.start(&pool, 1, cmd("geo.add_note"), label, work);
    }
    pool.submit(Queue::Background, "test.after", |_| ()).wait();

    let taken = jobs.take_ended(&pool, false);
    assert_eq!(taken.len(), ENDED_KEPT + 10);
    for (id, ..) in taken {
        assert!(jobs.iter().any(|job| job.id == id), "{id:?} is not listed");
    }
    jobs.take_ended(&pool, false);
    assert_eq!(jobs.iter().count(), ENDED_KEPT);
}
