use crate::store::{Result, Store};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EditorText {
    pub title: String,
    pub text: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct EditorDraft {
    pub version: u8,
    pub id: String,
    pub revision: i64,
    pub value: EditorText,
    pub base: EditorText,
    pub pending: Option<EditorText>,
}
pub fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS text_editor_drafts(item_id TEXT PRIMARY KEY REFERENCES items(id) ON DELETE CASCADE,revision INTEGER NOT NULL,payload TEXT NOT NULL);").map_err(|e|e.to_string())
}
impl Store {
    pub fn editor_draft(&self, id: &str) -> Result<Option<EditorDraft>> {
        let payload: Option<String> = self
            .db
            .lock()
            .map_err(|e| e.to_string())?
            .query_row(
                "SELECT payload FROM text_editor_drafts WHERE item_id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        payload
            .map(|value| serde_json::from_str(&value).map_err(|e| format!("草稿无法读取：{e}")))
            .transpose()
    }
    pub fn put_editor_draft(&self, draft: &EditorDraft) -> Result<()> {
        if draft.version != 1 || draft.revision <= 0 {
            return Err("草稿版本无效".into());
        }
        let payload = serde_json::to_string(draft).map_err(|e| e.to_string())?;
        let db = self.db.lock().map_err(|e| e.to_string())?;
        let kind: Option<String> = db
            .query_row("SELECT kind FROM items WHERE id=?1", [&draft.id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| e.to_string())?;
        if kind.as_deref() != Some("text") {
            return Err("文字内容已不存在，草稿未写入".into());
        }
        db.execute("INSERT INTO text_editor_drafts(item_id,revision,payload) VALUES(?1,?2,?3) ON CONFLICT(item_id) DO UPDATE SET revision=excluded.revision,payload=excluded.payload WHERE excluded.revision>=text_editor_drafts.revision",params![draft.id,draft.revision,payload]).map_err(|e|e.to_string())?;
        Ok(())
    }
    pub fn clear_editor_draft(&self, id: &str, through_revision: i64) -> Result<()> {
        self.db
            .lock()
            .map_err(|e| e.to_string())?
            .execute(
                "DELETE FROM text_editor_drafts WHERE item_id=?1 AND revision<=?2",
                params![id, through_revision],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Input;
    fn draft(id: &str, revision: i64) -> EditorDraft {
        EditorDraft {
            version: 1,
            id: id.into(),
            revision,
            value: EditorText {
                title: "draft".into(),
                text: " \n未完成".into(),
            },
            base: EditorText {
                title: String::new(),
                text: "original".into(),
            },
            pending: Some(EditorText {
                title: "saved next".into(),
                text: "snapshot".into(),
            }),
        }
    }
    #[test]
    fn older_checkpoints_and_clears_cannot_overwrite_new_input() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        let item = store
            .import(&Input::Text("original".into(), "test".into()), |_| {})
            .unwrap();
        let newest = draft(&item.id, 20);
        store.put_editor_draft(&newest).unwrap();
        store.put_editor_draft(&draft(&item.id, 10)).unwrap();
        store.clear_editor_draft(&item.id, 10).unwrap();
        assert_eq!(store.editor_draft(&item.id).unwrap(), Some(newest));
        store.clear_editor_draft(&item.id, 20).unwrap();
        assert!(store.editor_draft(&item.id).unwrap().is_none());
    }
    #[test]
    fn recovery_checkpoint_survives_restart_and_is_removed_with_its_item() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        let store = Store::open(root.clone()).unwrap();
        let item = store
            .import(&Input::Text("original".into(), "test".into()), |_| {})
            .unwrap();
        let saved = draft(&item.id, 20);
        store.put_editor_draft(&saved).unwrap();
        drop(store);
        let store = Store::open(root).unwrap();
        assert_eq!(store.editor_draft(&item.id).unwrap(), Some(saved));
        assert_eq!(
            store.get(&item.id).unwrap().text.as_deref(),
            Some("original")
        );
        store.delete(&item.id).unwrap();
        assert!(store.editor_draft(&item.id).unwrap().is_none());
    }
    #[test]
    fn invalid_or_deleted_targets_never_create_orphan_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("app")).unwrap();
        assert!(store.put_editor_draft(&draft("missing", 10)).is_err());
        let item = store
            .import(&Input::Text("original".into(), "test".into()), |_| {})
            .unwrap();
        let mut invalid = draft(&item.id, 10);
        invalid.version = 2;
        assert!(store.put_editor_draft(&invalid).is_err());
        assert!(store.editor_draft(&item.id).unwrap().is_none());
    }
}
