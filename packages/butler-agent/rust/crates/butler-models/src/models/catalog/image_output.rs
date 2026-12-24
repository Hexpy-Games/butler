//! Image-output facts are separate from chat admission and token pricing.
use super::ModelProviderMetadata;
use crate::models::ModelCatalogError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImageOutputEndpoint {
    OpenaiImages,
    GeminiInteractions,
    XaiImages,
    DashscopeImages,
    ZaiImages,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImageMask {
    Alpha,
    None,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImageSizeKind {
    Pixels,
    AspectRatio,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ImageOutputCapability {
    pub endpoint: ImageOutputEndpoint,
    pub edit: bool,
    pub mask: ImageMask,
    pub size_kind: ImageSizeKind,
    pub sizes: Vec<String>,
    pub qualities: Vec<String>,
    /// Qualities a call may name that the settings screens do not offer.
    #[serde(default)]
    pub extra_qualities: Vec<String>,
    pub default_quality: Option<String>,
    pub transparent_background: bool,
    pub max_input_images: u32,
    pub pricing: Option<ImageOutputPricing>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ImageOutputPricing {
    Tokens {
        text_input_usd_per_mtok: f64,
        image_input_usd_per_mtok: f64,
        image_output_usd_per_mtok: f64,
        source_url: String,
        as_of: String,
    },
    PerImage {
        #[serde(default)]
        usd: Option<f64>,
        #[serde(default)]
        usd_by_quality: BTreeMap<String, f64>,
        /// Conditional prices; the first rate whose conditions all hold wins over the fields above.
        #[serde(default)]
        rates: Vec<ImageOutputRate>,
        /// Price of each input image.
        #[serde(default)]
        input_usd: f64,
        source_url: String,
        as_of: String,
    },
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ImageOutputRate {
    pub usd: f64,
    #[serde(default)]
    pub quality: Option<String>,
    /// Holds when the output has more pixels than this.
    #[serde(default)]
    pub above_pixels: Option<u64>,
    /// Holds only when the request carried input images.
    #[serde(default)]
    pub with_input: bool,
}
impl ImageOutputRate {
    fn matches(&self, call: &BilledImageCall<'_>) -> bool {
        self.quality
            .as_deref()
            .is_none_or(|q| call.quality == Some(q))
            && self
                .above_pixels
                .is_none_or(|threshold| call.output_pixels.is_some_and(|pixels| pixels > threshold))
            && (!self.with_input || call.input_images > 0)
    }
}
pub struct BilledImageCall<'a> {
    pub input_text_tokens: Option<u64>,
    pub input_image_tokens: Option<u64>,
    pub output_image_tokens: Option<u64>,
    pub quality: Option<&'a str>,
    pub images: u32,
    pub input_images: u32,
    pub output_pixels: Option<u64>,
}
impl ModelProviderMetadata {
    pub fn is_image_output(&self) -> bool {
        self.image_output.is_some()
            || self
                .output_modalities
                .as_ref()
                .is_some_and(|modalities| modalities.iter().any(|modality| modality == "image"))
    }
}
impl ImageOutputCapability {
    pub fn accepted_qualities(&self) -> Vec<String> {
        self.qualities
            .iter()
            .chain(&self.extra_qualities)
            .cloned()
            .collect()
    }

    pub(crate) fn valid_quality(&self, quality: Option<&str>) -> bool {
        match quality {
            Some(q) => self.qualities.iter().any(|value| value == q),
            None => self.qualities.is_empty(),
        }
    }
    pub(super) fn validate(&self) -> Result<(), ModelCatalogError> {
        if !self.valid_quality(self.default_quality.as_deref()) {
            return Err(ModelCatalogError::rejected(
                "Image default quality is unavailable.",
            ));
        }
        Ok(())
    }
}
impl ImageOutputPricing {
    pub fn estimated_cost(&self, call: &BilledImageCall<'_>) -> Option<f64> {
        match self {
            Self::Tokens {
                text_input_usd_per_mtok: t,
                image_input_usd_per_mtok: i,
                image_output_usd_per_mtok: o,
                ..
            } => {
                let text = call.input_text_tokens;
                let input = call.input_image_tokens;
                let output = call.output_image_tokens;
                if text.is_none() && input.is_none() && output.is_none() {
                    return None;
                }
                Some(
                    (text.unwrap_or(0) as f64 * t
                        + input.unwrap_or(0) as f64 * i
                        + output.unwrap_or(0) as f64 * o)
                        / 1e6,
                )
            }
            Self::PerImage {
                usd_by_quality,
                usd,
                rates,
                input_usd,
                ..
            } => rates
                .iter()
                .find(|rate| rate.matches(call))
                .map(|rate| rate.usd)
                .or_else(|| call.quality.and_then(|q| usd_by_quality.get(q)).copied())
                .or(*usd)
                .map(|unit| {
                    unit * f64::from(call.images) + input_usd * f64::from(call.input_images)
                }),
        }
    }
}

impl crate::models::ModelCatalog {
    pub fn image_output_models(&self) -> Vec<ModelProviderMetadata> {
        self.static_catalog
            .models
            .iter()
            .filter(|m| m.is_image_output())
            .cloned()
            .collect()
    }
}
