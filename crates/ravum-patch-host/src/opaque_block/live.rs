use std::sync::Arc;

use ravum_protocol::{BuildOutput, EvidenceRecord, RejectReason, SnapshotId};

use super::{layout_refusal, OpaqueBlock, PreparedOpaqueBlock, StateBuffer};
use crate::ArcSlot;

struct Link {
    versions: ArcSlot<PreparedOpaqueBlock>,
}

pub struct OpaqueEditor {
    link: Arc<Link>,
}

pub struct OpaqueRunner {
    link: Arc<Link>,
    state: StateBuffer,
}

impl OpaqueBlock {
    /// Move state into the single audio runner. Keep the editor outside the
    /// callback and drop the runner after the device has stopped.
    pub fn split(self) -> (OpaqueEditor, OpaqueRunner) {
        let link = Arc::new(Link {
            versions: ArcSlot::new(Arc::new(self.module)),
        });
        (
            OpaqueEditor {
                link: Arc::clone(&link),
            },
            OpaqueRunner {
                link,
                state: self.state,
            },
        )
    }
}

impl OpaqueEditor {
    /// Publish a module of the same state schema for the next block.
    ///
    /// Another schema is refused even with a matching `migrate` (HR-1.9): a
    /// native `migrate` may allocate and has no bound, so it cannot run in the
    /// callback, and running it elsewhere would lose the updates of the blocks
    /// processed meanwhile. Stop the device and use
    /// [`OpaqueRunner::into_block`] with [`OpaqueBlock::replace`].
    pub fn update(
        &mut self,
        candidate: PreparedOpaqueBlock,
        build: &BuildOutput,
        evidence: Option<&EvidenceRecord>,
        current_snapshot: &SnapshotId,
    ) -> Result<(), RejectReason> {
        candidate.authorize(build, evidence, current_snapshot)?;
        let active = self.link.versions.load_owning();
        if active.schema != candidate.schema {
            let expected = active.schema.clone();
            return Err(
                if candidate.migrate_from.as_deref() == Some(active.schema()) {
                    RejectReason::LiveStateMigrationRefused {
                        expected,
                        found: candidate.schema.clone(),
                    }
                } else {
                    RejectReason::StateSchemaChanged {
                        expected,
                        found: candidate.schema.clone(),
                    }
                },
            );
        }
        if active.layout != candidate.layout {
            return Err(layout_refusal(candidate.layout));
        }
        self.link.versions.store(Arc::new(candidate));
        Ok(())
    }
}

impl OpaqueRunner {
    /// Audio path. A new module is taken up at a block boundary.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> usize {
        let active = self.link.versions.enter();
        active.render(&mut self.state, input, output)
    }

    /// Once the device has stopped: give the state back for an exclusive
    /// [`OpaqueBlock::replace`], which may migrate it.
    pub fn into_block(self) -> OpaqueBlock {
        OpaqueBlock {
            module: Arc::clone(&self.link.versions.load_owning()),
            state: self.state,
        }
    }
}
