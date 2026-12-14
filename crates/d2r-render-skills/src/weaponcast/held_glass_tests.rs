//! CPU-only recording endpoints for the two indexed write bodies. The row data is synthetic.
use super::{bad, ItemPoseKey, Result};
use crate::{map_actor::MeshSlot, need};
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Destination {
    Standard(usize),
    Glass(usize),
}

struct Buffer(Destination);
impl Buffer {
    fn size(&self) -> u64 { 20 }
}

#[derive(Default)]
struct Recorder {
    writes: RefCell<Vec<(Destination, Vec<u8>)>>,
    skipped: RefCell<Vec<usize>>,
}

impl Recorder {
    fn write_buffer(&self, buffer: &Buffer, offset: u64, bytes: &[u8]) {
        assert_eq!(offset, 0);
        self.writes.borrow_mut().push((buffer.0, bytes.to_vec()));
    }
}

struct GlassBuffers { buffers: [(Buffer, ()); 2] }
struct Glass { meshes: [(); 2], gpu: Option<GlassBuffers> }
struct StandardBuffers { vbs: [(Buffer, ()); 2] }
struct Model { path: &'static str, gpu: Option<StandardBuffers>, glass: Glass }
struct Models { models: [Model; 1] }

impl Glass {
    fn write_index(&self, queue: &Recorder, i: usize, bytes: &[u8]) -> Result<()> {
        if self.gpu.is_none() {
            queue.skipped.borrow_mut().push(i);
        }
        include!("../../../d2r-render-actor/src/glass_write_index.in")
    }
}

impl Models {
    fn write_vertices_indexed(&self, queue: &Recorder, model_idx: usize, indices: &[MeshSlot], rows: &[Vec<u8>]) -> Result<usize> {
        include!("../../../d2r-render-actor/src/model_write_indexed.in")
    }
}

#[test]
fn held_glass_receives_changed_rows_and_same_time_rebind() {
    use Destination::{Glass as G, Standard as S};
    let slots = [
        MeshSlot { standard: Some(1), glass: None },
        MeshSlot { standard: None, glass: Some(0) },
        MeshSlot { standard: Some(0), glass: Some(1) },
    ];
    let bound = || GlassBuffers { buffers: [(Buffer(G(0)), ()), (Buffer(G(1)), ())] };
    let mut models = Models { models: [Model {
        path: "fixture",
        gpu: Some(StandardBuffers { vbs: [(Buffer(S(0)), ()), (Buffer(S(1)), ())] }),
        glass: Glass { meshes: [(); 2], gpu: Some(bound()) },
    }] };
    let first = [vec![1u8; 20], vec![2; 20], vec![3; 20]];
    let second = [vec![4u8; 20], vec![5; 20], vec![6; 20]];
    let mut last = None;
    let mut submit = |models: &Models, time, epoch, rows: &[Vec<u8>]| {
        let q = Recorder::default();
        let key = ItemPoseKey::new("1hs_neutral", time, None, (17, epoch));
        if last.as_ref() != Some(&key) {
            models.write_vertices_indexed(&q, 0, &slots, rows).unwrap();
            last = Some(key);
        }
        (q.writes.into_inner(), q.skipped.into_inner())
    };
    let all = |r: &[Vec<u8>]| vec![
        (S(1), r[0].clone()), (G(0), r[1].clone()),
        (S(0), r[2].clone()), (G(1), r[2].clone()),
    ];
    assert_eq!(submit(&models, 0.25, 1, &first), (all(&first), vec![]));
    assert_eq!(submit(&models, 0.50, 1, &second), (all(&second), vec![]));

    // The Standard model remains available when a glass bind is withheld.
    models.models[0].glass.gpu = None;
    assert_eq!(submit(&models, 0.50, 2, &second),
        (vec![(S(1), second[0].clone()), (S(0), second[2].clone())], vec![0, 1]));
    assert_eq!(submit(&models, 0.50, 2, &second), (vec![], vec![]));
    models.models[0].glass.gpu = Some(bound());
    assert_eq!(submit(&models, 0.50, 3, &second), (all(&second), vec![]));
}
