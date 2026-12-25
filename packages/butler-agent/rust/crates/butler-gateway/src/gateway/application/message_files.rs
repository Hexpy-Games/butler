//! App SQLite owns upload rows and download identity; file I/O stays in its required port.

use std::io::Read;

use bytes::Bytes;
use rusqlite::{Connection, OptionalExtension, params};

use super::{
    AppApplication, AppFileDownload, AppFileOrigin, AppFileUpload, AppMessageFileSnapshot,
    AppStorageError, GatewayApplicationError, app_error, public, read_model,
};
use crate::gateway::application::storage::AppStorageCode;
use crate::gateway::{AppFileWrite, ApplicationFuture, MessageFileRef};
use butler_core::public_text::trim_js_whitespace;

impl AppFileDownload {
    pub(in crate::gateway) async fn into_bytes(
        self,
    ) -> Result<(MessageFileRef, Bytes), GatewayApplicationError> {
        let Self {
            file, mut content, ..
        } = self;
        let bytes = tokio::task::spawn_blocking(move || {
            let mut bytes = Vec::new();
            content.read_to_end(&mut bytes)?;
            Ok::<_, std::io::Error>(Bytes::from(bytes))
        })
        .await
        .map_err(GatewayApplicationError::internal_from)?
        .map_err(GatewayApplicationError::internal_from)?;
        Ok((file, bytes))
    }
}

impl AppApplication {
    pub(super) fn message_file_origin_owned(
        &self,
        id: String,
    ) -> ApplicationFuture<Option<AppFileOrigin>> {
        let this = self.clone_handle();
        Box::pin(async move {
            this.storage
                .execute(move |db| file_origin(db, &id))
                .await
                .map_err(app_error)
        })
    }

    pub(super) async fn upload_message_file(
        &self,
        input: AppFileUpload,
    ) -> Result<MessageFileRef, GatewayApplicationError> {
        if let Some(tab) = input.browser_tab.clone() {
            return self.upload_browser_still(input, tab, None).await;
        }
        let owner = input
            .owner_session_id
            .as_deref()
            .map(trim_js_whitespace)
            .filter(|owner| !owner.is_empty())
            .map(str::to_owned);
        if let Some(session_id) = owner.clone() {
            self.storage
                .execute(move |db| ensure_chat(db, &session_id))
                .await
                .map_err(app_error)?;
        }
        let dimensions = super::image_dimensions::read(&input.bytes);
        let copied = input.copied;
        let written = self
            .dependencies
            .message_files
            .write_upload(AppFileWrite {
                name: input.name,
                mime_type: input.mime_type,
                bytes: input.bytes,
            })
            .await?;
        let row = self
            .storage
            .execute(move |db| insert_uploaded(db, owner.as_ref(), &written, dimensions, copied))
            .await
            .map_err(app_error)?;
        self.dependencies
            .message_files
            .prepare_uploaded(row.clone())
            .await?;
        read_model::message_file_ref(&row).map_err(app_error)
    }

    pub(super) async fn download_message_file(
        &self,
        id: String,
    ) -> Result<AppFileDownload, GatewayApplicationError> {
        let row = self.message_file_row(id).await?;
        let file = read_model::message_file_ref(&row).map_err(app_error)?;
        let (content, size) = self.dependencies.message_files.open_original(row).await?;
        Ok(AppFileDownload {
            file,
            content,
            size,
        })
    }
    pub(super) async fn message_file_metadata(
        &self,
        id: String,
    ) -> Result<MessageFileRef, GatewayApplicationError> {
        let row = self.message_file_row(id).await?;
        read_model::message_file_ref(&row).map_err(app_error)
    }

    async fn message_file_row(
        &self,
        id: String,
    ) -> Result<AppMessageFileSnapshot, GatewayApplicationError> {
        self.storage
            .execute(move |db| downloadable(db, &id))
            .await
            .map_err(|error| {
                if error.code() == "message_file_not_found" {
                    public(404, error.code(), &error.detail())
                } else {
                    app_error(error)
                }
            })
    }
}

fn ensure_chat(db: &Connection, id: &str) -> Result<(), AppStorageError> {
    let exists = db
        .query_row("SELECT id FROM chats WHERE id=?1", [id], |_| Ok(()))
        .optional()
        .map_err(AppStorageError::sqlite)?;
    if exists.is_none() {
        return Err(AppStorageError::new(
            AppStorageCode::UnknownChat,
            format!("Unknown chat: {id}"),
        ));
    }
    Ok(())
}

pub(super) fn insert_uploaded(
    db: &Connection,
    owner: Option<&String>,
    file: &super::MaterializedResponderFile,
    dimensions: Option<(u32, u32)>,
    copied: bool,
) -> Result<AppMessageFileSnapshot, AppStorageError> {
    let dimensions = dimensions.filter(|_| file.kind == "image");
    db.execute(
        "INSERT INTO message_files (id,owner_session_id,message_id,kind,mime_type,safe_name,\
         size_bytes,sha256,storage_name,created_at,width,height,copied) VALUES (?1,?2,NULL,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
        params![
            file.id,
            owner,
            file.kind,
            file.mime_type,
            file.safe_name,
            file.size_bytes,
            file.sha256,
            file.storage_name,
            file.created_at,
            dimensions.map(|size| size.0),
            dimensions.map(|size| size.1),
            copied
        ],
    )
    .map_err(AppStorageError::sqlite)?;
    super::admission::file(db, &file.id)?.ok_or_else(|| {
        AppStorageError::new(
            AppStorageCode::MessageFileNotFound,
            "Attachment file not found.",
        )
    })
}

fn downloadable(db: &Connection, id: &str) -> Result<AppMessageFileSnapshot, AppStorageError> {
    let row = super::admission::file(db, id)?.ok_or_else(not_found)?;
    if row.storage_name != row.id || !valid_file_id(&row.storage_name) {
        return Err(not_found());
    }
    Ok(row)
}

fn valid_file_id(id: &str) -> bool {
    let (Some(prefix), Some(tail)) = (id.get(..5), id.get(5..)) else {
        return false;
    };
    prefix.eq_ignore_ascii_case("file-")
        && tail.len() == 36
        && tail
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

fn not_found() -> AppStorageError {
    AppStorageError::new(
        AppStorageCode::MessageFileNotFound,
        "Attachment file not found.",
    )
}

/// The recorded original, and whether a later delivery of the same source
/// replaced this file on its 서랍 card. Version identity only, never content or time.
fn file_origin(db: &Connection, id: &str) -> Result<Option<AppFileOrigin>, AppStorageError> {
    let row = db
        .query_row(
            "SELECT origin_path,owner_session_id,source_label FROM message_files WHERE id=?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    let Some((Some(path), chat, source)) = row else {
        return Ok(None);
    };
    let superseded = match chat {
        Some(chat) => {
            let key = source.unwrap_or_else(|| format!("file:{id}"));
            super::library::superseded(db, &chat, &key, id)?
        }
        None => false,
    };
    Ok(Some(AppFileOrigin {
        path,
        latest: !superseded,
    }))
}
