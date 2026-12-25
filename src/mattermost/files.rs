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

    pub fn preview(
        self,
        file_id: &str,
        has_preview_image: bool,
    ) -> Result<FetchedImage, MattermostError> {
        let trimmed_id = file_id.trim();
        if trimmed_id.is_empty() {
            return Err(MattermostError::InvalidInput(
                "File ID is required".to_string(),
            ));
        }
        let encoded_id = percent_encode_path_segment(trimmed_id);
        let base = format!("/api/v4/files/{encoded_id}");
        let paths: Vec<String> = if has_preview_image {
            vec![format!("{base}/preview"), base]
        } else {
            vec![base]
        };

        let mut last_err = MattermostError::Decode("Failed to load file preview".to_string());
        for path in paths {
            match self.0.get_image(&path, "file preview") {
                Ok(img) => return Ok(img),
                Err(err) => last_err = err,
            }
        }
        Err(last_err)
    }
}
