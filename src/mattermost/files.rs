use super::client::{
    ServerSession, build_multipart_file_body, multipart_boundary, percent_encode_path_segment,
};
use super::error::MattermostError;
use super::models::{FetchedImage, FileInfo, FileUploadResponse};

#[derive(Clone, Copy)]
pub struct FilesScope<'a>(pub(crate) &'a ServerSession);

impl<'a> FilesScope<'a> {
    pub fn upload(
        self,
        channel_id: &str,
        filename: &str,
        bytes: &[u8],
    ) -> Result<FileInfo, MattermostError> {
        let boundary = multipart_boundary("----MattermostUploadBoundary");
        let body = build_multipart_file_body(&boundary, channel_id, filename, bytes);
        let parsed: FileUploadResponse =
            self.0
                .post_multipart_json("/api/v4/files", &boundary, body)?;
        parsed.file_infos.into_iter().next().ok_or_else(|| {
            MattermostError::Decode("Server did not return uploaded file metadata.".to_string())
        })
    }

    pub fn fetch_preview(&self, file_id: &str) -> Result<FetchedImage, MattermostError> {
        let encoded_id = self.encoded_file_id(file_id)?;
        self.0.get_image(
            &format!("/api/v4/files/{encoded_id}/preview"),
            "file preview",
        )
    }

    pub fn fetch_raw(&self, file_id: &str) -> Result<FetchedImage, MattermostError> {
        let encoded_id = self.encoded_file_id(file_id)?;
        self.0
            .get_image(&format!("/api/v4/files/{encoded_id}"), "file preview")
    }

    fn encoded_file_id(&self, file_id: &str) -> Result<String, MattermostError> {
        let trimmed_id = file_id.trim();
        if trimmed_id.is_empty() {
            return Err(MattermostError::InvalidInput(
                "File ID is required".to_string(),
            ));
        }
        Ok(percent_encode_path_segment(trimmed_id))
    }

    #[cfg(test)]
    pub fn preview(
        self,
        file_id: &str,
        has_preview_image: bool,
    ) -> Result<FetchedImage, MattermostError> {
        if has_preview_image {
            match self.fetch_preview(file_id) {
                Ok(img) => Ok(img),
                Err(_) => self.fetch_raw(file_id),
            }
        } else {
            self.fetch_raw(file_id)
        }
    }
}
