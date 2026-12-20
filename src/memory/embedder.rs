//! CPU-only local embedding generator powered by `fastembed` (`BGESmallENV15`, 384 dims).
//!
//! Explicitly pins ONNX Runtime to CPU (`AutoDevicePolicy::PreferCPU`) so it never
//! competes with Ollama for GPU VRAM. Hot-path calls use `try_embed_query`, which
//! never triggers a blocking download or cold load if the model is not yet warmed up.

use crate::memory::store::EMBEDDING_DIMS;
use anyhow::{anyhow, Result};
use fastembed::{
    AutoDevicePolicy, EmbeddingModel, InitOptionsUserDefined, Pooling, QuantizationMode,
    TextEmbedding, TextInitOptions, TokenizerFiles, UserDefinedEmbeddingModel,
};
use std::path::Path;
use std::sync::{Mutex, OnceLock};

/// Recommended BGE v1.5 retrieval instruction prefix for queries.
const BGE_QUERY_PREFIX: &str = "Represent this sentence for searching relevant passages: ";
const BGE_HF_REPO: &str = "Xenova/bge-small-en-v1.5";

static EMBEDDER: OnceLock<Option<Mutex<TextEmbedding>>> = OnceLock::new();

fn build_model(cache_dir: &Path) -> Result<TextEmbedding> {
    std::fs::create_dir_all(cache_dir)?;
    let opts = TextInitOptions::new(EmbeddingModel::BGESmallENV15)
        .with_cache_dir(cache_dir.to_path_buf())
        .with_auto_device(AutoDevicePolicy::PreferCPU)
        .with_show_download_progress(false);
    match TextEmbedding::try_new(opts) {
        Ok(m) => Ok(m),
        Err(first_err) => {
            // If an expired local ~/.cache/huggingface/token causes a 401 on this public repo,
            // fall back to an explicit anonymous hf-hub fetch (with_token(None)).
            build_model_anonymous(cache_dir).map_err(|anon_err| {
                anyhow!("fastembed init failed: {first_err}; anonymous fallback failed: {anon_err}")
            })
        }
    }
}

fn build_model_anonymous(cache_dir: &Path) -> Result<TextEmbedding> {
    let cache = hf_hub::Cache::new(cache_dir.to_path_buf());
    let api = hf_hub::api::sync::ApiBuilder::from_cache(cache)
        .with_token(None)
        .with_progress(false)
        .build()?;
    let repo = api.model(BGE_HF_REPO.to_string());
    let onnx_file = std::fs::read(repo.get("onnx/model.onnx")?)?;
    let tokenizer_files = TokenizerFiles {
        tokenizer_file: std::fs::read(repo.get("tokenizer.json")?)?,
        config_file: std::fs::read(repo.get("config.json")?)?,
        special_tokens_map_file: std::fs::read(repo.get("special_tokens_map.json")?)?,
        tokenizer_config_file: std::fs::read(repo.get("tokenizer_config.json")?)?,
    };
    let user_model = UserDefinedEmbeddingModel::new(onnx_file, tokenizer_files)
        .with_pooling(Pooling::Cls)
        .with_quantization(QuantizationMode::None);
    let opts = InitOptionsUserDefined::new().with_auto_device(AutoDevicePolicy::PreferCPU);
    TextEmbedding::try_new_from_user_defined(user_model, opts)
        .map_err(|e| anyhow!("fastembed user-defined init failed: {e}"))
}

/// Initializes the global CPU embedding model once (safe to call in background `warm_up`).
pub fn init(cache_dir: &Path) -> bool {
    EMBEDDER
        .get_or_init(|| match build_model(cache_dir) {
            Ok(model) => Some(Mutex::new(model)),
            Err(e) => {
                eprintln!("memory embedder unavailable (falling back to FTS5): {e:#}");
                None
            }
        })
        .is_some()
}

/// Returns a reference to the model only if it has already been initialized.
fn get_if_ready() -> Option<&'static Mutex<TextEmbedding>> {
    EMBEDDER.get().and_then(|opt| opt.as_ref())
}

/// Hot-path query embedding: returns `None` immediately if the model isn't warm yet
/// so retrieval stays well under 30 ms and falls back cleanly to FTS5 BM25.
pub fn try_embed_query(text: &str) -> Option<Vec<f32>> {
    let model = get_if_ready()?;
    let prefixed = format!("{BGE_QUERY_PREFIX}{}", text.trim());
    embed_with_mutex(model, &prefixed).ok()
}

/// Background-path passage embedding (initializes the model on CPU if needed).
pub fn embed_passage(text: &str, cache_dir: &Path) -> Option<Vec<f32>> {
    if !init(cache_dir) {
        return None;
    }
    let model = get_if_ready()?;
    embed_with_mutex(model, text.trim()).ok()
}

fn embed_with_mutex(model: &Mutex<TextEmbedding>, text: &str) -> Result<Vec<f32>> {
    if text.is_empty() {
        return Err(anyhow!("empty text"));
    }
    let mut guard = model.lock().map_err(|_| anyhow!("embedder mutex poisoned"))?;
    let mut out = guard
        .embed(vec![text], None)
        .map_err(|e| anyhow!("fastembed embed failed: {e}"))?;
    let vec = out
        .pop()
        .ok_or_else(|| anyhow!("fastembed returned no vectors"))?;
    if vec.len() != EMBEDDING_DIMS {
        return Err(anyhow!(
            "unexpected embedding dimensions: expected {EMBEDDING_DIMS}, got {}",
            vec.len()
        ));
    }
    Ok(normalize(vec))
}

pub fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-6 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_produces_unit_vector() {
        let v = normalize(vec![3.0, 4.0, 0.0]);
        let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-5);
    }

    #[test]
    fn cold_try_embed_does_not_block() {
        // When uninitialized, try_embed_query returns immediately in <1 ms.
        let t0 = std::time::Instant::now();
        let _ = try_embed_query("cargo build failed with E0433");
        assert!(t0.elapsed().as_millis() < 50);
    }

    #[test]
    #[ignore]
    fn live_bge_small_loads_384_dims() {
        let dir = std::env::temp_dir().join("lizi-bge-live-test");
        let mut model = build_model(&dir).expect("BGESmallENV15 should load");
        let vecs = model.embed(vec!["cargo build failed with E0433"], None).unwrap();
        assert_eq!(vecs.len(), 1);
        assert_eq!(vecs[0].len(), EMBEDDING_DIMS);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
