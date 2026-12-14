//! Reversible Undo/Redo command history for `SceneDocument`.

use crate::document::{SceneDocument, SceneEntity};

#[derive(Debug, Clone)]
pub enum EditorCommand {
    Create {
        entity: SceneEntity,
    },
    Delete {
        index: usize,
        entity: SceneEntity,
    },
    Update {
        before: SceneEntity,
        after: SceneEntity,
    },
}

#[derive(Debug, Default)]
pub struct UndoStack {
    undo: Vec<EditorCommand>,
    redo: Vec<EditorCommand>,
    max_depth: usize,
}

impl UndoStack {
    pub fn new(max_depth: usize) -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            max_depth: max_depth.max(8),
        }
    }

    pub fn execute(&mut self, doc: &mut SceneDocument, cmd: EditorCommand) {
        apply_command(doc, &cmd);
        self.undo.push(cmd);
        if self.undo.len() > self.max_depth {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self, doc: &mut SceneDocument) -> bool {
        let Some(cmd) = self.undo.pop() else {
            return false;
        };
        revert_command(doc, &cmd);
        self.redo.push(cmd);
        true
    }

    pub fn redo(&mut self, doc: &mut SceneDocument) -> bool {
        let Some(cmd) = self.redo.pop() else {
            return false;
        };
        apply_command(doc, &cmd);
        self.undo.push(cmd);
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

fn apply_command(doc: &mut SceneDocument, cmd: &EditorCommand) {
    match cmd {
        EditorCommand::Create { entity } => {
            doc.entities.push(entity.clone());
            if entity.id >= doc.next_id {
                doc.next_id = entity.id + 1;
            }
        }
        EditorCommand::Delete { entity, .. } => {
            doc.entities.retain(|e| e.id != entity.id);
        }
        EditorCommand::Update { after, .. } => {
            if let Some(slot) = doc.find_mut(after.id) {
                *slot = after.clone();
            }
        }
    }
}

fn revert_command(doc: &mut SceneDocument, cmd: &EditorCommand) {
    match cmd {
        EditorCommand::Create { entity } => {
            doc.entities.retain(|e| e.id != entity.id);
        }
        EditorCommand::Delete { index, entity } => {
            let idx = (*index).min(doc.entities.len());
            doc.entities.insert(idx, entity.clone());
        }
        EditorCommand::Update { before, .. } => {
            if let Some(slot) = doc.find_mut(before.id) {
                *slot = before.clone();
            }
        }
    }
}
