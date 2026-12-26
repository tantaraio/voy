use crate::Resource;
use kiddo::float::kdtree::KdTree;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use super::hash;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Hash)]

pub struct Document {
    pub id: String,
    pub title: String,
    pub url: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum Query {
    // TODO: support query in string
    // Phrase(String)
    Embeddings(Vec<f32>),
}

// Wasm has a 4GB memory limit. Should make sure the bucket size and capacity
// doesn't exceed it and cause stack overflow.
// More detail: https://v8.dev/blog/4gb-wasm-memory
const BUCKET_SIZE: usize = 32;
const EMBEDDING_DIM: usize = 768;

pub type Tree = KdTree<f32, u64, EMBEDDING_DIM, BUCKET_SIZE, u16>;

#[inline]
pub(crate) fn pad_embedding(src: &[f32]) -> [f32; EMBEDDING_DIM] {
    let mut out = [0.0f32; EMBEDDING_DIM];
    let len = src.len().min(EMBEDDING_DIM);
    out[..len].copy_from_slice(&src[..len]);
    out
}

/// Squared Euclidean distance for 768-dimensional `f32` embeddings.
///
/// Uses four independent SIMD accumulators on x86-64 AVX2/FMA (32 elements per
/// iteration) and four independent scalar accumulators on other targets.
#[inline]
pub(crate) fn squared_euclidean_768(a: &[f32; EMBEDDING_DIM], b: &[f32; EMBEDDING_DIM]) -> f32 {
    #[cfg(target_arch = "x86_64")]
    {
        #[cfg(all(target_feature = "avx2", target_feature = "fma"))]
        {
            // SAFETY: target features verified at compile time.
            return unsafe { squared_euclidean_768_avx2_fma(a, b) };
        }
        #[cfg(not(all(target_feature = "avx2", target_feature = "fma")))]
        {
            if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma") {
                // SAFETY: AVX2 and FMA verified via runtime CPU feature detection.
                return unsafe { squared_euclidean_768_avx2_fma(a, b) };
            }
            if std::is_x86_feature_detected!("avx2") {
                // SAFETY: AVX2 verified via runtime CPU feature detection.
                return unsafe { squared_euclidean_768_avx2(a, b) };
            }
        }
    }
    squared_euclidean_768_scalar(a, b)
}

#[inline]
pub(crate) fn squared_euclidean_768_scalar(
    a: &[f32; EMBEDDING_DIM],
    b: &[f32; EMBEDDING_DIM],
) -> f32 {
    let mut s0 = 0.0f32;
    let mut s1 = 0.0f32;
    let mut s2 = 0.0f32;
    let mut s3 = 0.0f32;

    for (ca, cb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let d0 = ca[0] - cb[0];
        let d1 = ca[1] - cb[1];
        let d2 = ca[2] - cb[2];
        let d3 = ca[3] - cb[3];
        s0 += d0 * d0;
        s1 += d1 * d1;
        s2 += d2 * d2;
        s3 += d3 * d3;
    }

    (s0 + s1) + (s2 + s3)
}

#[cfg(target_arch = "x86_64")]
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn hsum256_ps(v: std::arch::x86_64::__m256) -> f32 {
    use std::arch::x86_64::*;
    let lo = _mm256_castps256_ps128(v);
    let hi = _mm256_extractf128_ps(v, 1);
    let sum128 = _mm_add_ps(lo, hi);
    let shuf = _mm_movehdup_ps(sum128);
    let sums = _mm_add_ps(sum128, shuf);
    let shuf2 = _mm_movehl_ps(sums, sums);
    _mm_cvtss_f32(_mm_add_ss(sums, shuf2))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2", enable = "fma")]
unsafe fn squared_euclidean_768_avx2_fma(
    a: &[f32; EMBEDDING_DIM],
    b: &[f32; EMBEDDING_DIM],
) -> f32 {
    use std::arch::x86_64::*;
    let pa = a.as_ptr();
    let pb = b.as_ptr();
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut acc2 = _mm256_setzero_ps();
    let mut acc3 = _mm256_setzero_ps();

    let mut i = 0usize;
    while i < EMBEDDING_DIM {
        let d0 = _mm256_sub_ps(_mm256_loadu_ps(pa.add(i)), _mm256_loadu_ps(pb.add(i)));
        let d1 = _mm256_sub_ps(
            _mm256_loadu_ps(pa.add(i + 8)),
            _mm256_loadu_ps(pb.add(i + 8)),
        );
        let d2 = _mm256_sub_ps(
            _mm256_loadu_ps(pa.add(i + 16)),
            _mm256_loadu_ps(pb.add(i + 16)),
        );
        let d3 = _mm256_sub_ps(
            _mm256_loadu_ps(pa.add(i + 24)),
            _mm256_loadu_ps(pb.add(i + 24)),
        );
        acc0 = _mm256_fmadd_ps(d0, d0, acc0);
        acc1 = _mm256_fmadd_ps(d1, d1, acc1);
        acc2 = _mm256_fmadd_ps(d2, d2, acc2);
        acc3 = _mm256_fmadd_ps(d3, d3, acc3);
        i += 32;
    }

    let sum = _mm256_add_ps(_mm256_add_ps(acc0, acc1), _mm256_add_ps(acc2, acc3));
    hsum256_ps(sum)
}

#[cfg(all(
    target_arch = "x86_64",
    not(all(target_feature = "avx2", target_feature = "fma"))
))]
#[target_feature(enable = "avx2")]
unsafe fn squared_euclidean_768_avx2(a: &[f32; EMBEDDING_DIM], b: &[f32; EMBEDDING_DIM]) -> f32 {
    use std::arch::x86_64::*;
    let pa = a.as_ptr();
    let pb = b.as_ptr();
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut acc2 = _mm256_setzero_ps();
    let mut acc3 = _mm256_setzero_ps();

    let mut i = 0usize;
    while i < EMBEDDING_DIM {
        let d0 = _mm256_sub_ps(_mm256_loadu_ps(pa.add(i)), _mm256_loadu_ps(pb.add(i)));
        let d1 = _mm256_sub_ps(
            _mm256_loadu_ps(pa.add(i + 8)),
            _mm256_loadu_ps(pb.add(i + 8)),
        );
        let d2 = _mm256_sub_ps(
            _mm256_loadu_ps(pa.add(i + 16)),
            _mm256_loadu_ps(pb.add(i + 16)),
        );
        let d3 = _mm256_sub_ps(
            _mm256_loadu_ps(pa.add(i + 24)),
            _mm256_loadu_ps(pb.add(i + 24)),
        );
        acc0 = _mm256_add_ps(acc0, _mm256_mul_ps(d0, d0));
        acc1 = _mm256_add_ps(acc1, _mm256_mul_ps(d1, d1));
        acc2 = _mm256_add_ps(acc2, _mm256_mul_ps(d2, d2));
        acc3 = _mm256_add_ps(acc3, _mm256_mul_ps(d3, d3));
        i += 32;
    }

    let sum = _mm256_add_ps(_mm256_add_ps(acc0, acc1), _mm256_add_ps(acc2, acc3));
    hsum256_ps(sum)
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Index {
    // "IDX" is set to u16 to optimize CPU cache.
    // Read more: https://github.com/sdd/kiddo/blob/7a0bb6ecce39963b27ffdca913c6be7a265e3523/src/types.rs#L35
    pub tree: Tree,
    pub data: HashMap<u64, Document>,
}

pub fn index(resource: Resource) -> anyhow::Result<Index> {
    let data_vec: Vec<(u64, Document)> = resource
        .embeddings
        .iter()
        .map(|resource| Document {
            id: resource.id.to_owned(),
            title: resource.title.to_owned(),
            url: resource.url.to_owned(),
        })
        .map(|document| (hash(&document), document))
        .collect();

    let data: HashMap<u64, Document> = data_vec.clone().into_iter().collect();

    let mut tree: Tree = KdTree::new();

    resource
        .embeddings
        .iter()
        .zip(data_vec.iter())
        .for_each(|(resource, data)| {
            let query = pad_embedding(&resource.embeddings);
            // "item" holds the position of the document in "data"
            tree.add(&query, data.0);
        });

    Ok(Index { tree, data })
}

pub fn search<'a>(index: &'a Index, query: &'a Query, k: usize) -> anyhow::Result<Vec<Document>> {
    let query = match query {
        Query::Embeddings(q) => pad_embedding(q),
    };

    let neighbors = index.tree.nearest_n(&query, k, &squared_euclidean_768);

    let mut result: Vec<Document> = Vec::with_capacity(neighbors.len());

    for neighbor in &neighbors {
        let doc = index.data.get(&neighbor.item);
        if let Some(document) = doc {
            result.push(document.to_owned());
        }
    }

    Ok(result)
}

pub fn add<'a>(index: &'a mut Index, resource: &'a Resource) {
    for item in &resource.embeddings {
        let query = pad_embedding(&item.embeddings);
        let doc = Document {
            id: item.id.to_owned(),
            title: item.title.to_owned(),
            url: item.url.to_owned(),
        };
        let id = hash(&doc);
        index.data.insert(id, doc);
        index.tree.add(&query, id);
    }
}

pub fn remove<'a>(index: &'a mut Index, resource: &'a Resource) {
    for item in &resource.embeddings {
        let query = pad_embedding(&item.embeddings);
        let id = hash(&Document {
            id: item.id.to_owned(),
            title: item.title.to_owned(),
            url: item.url.to_owned(),
        });

        index.tree.remove(&query, id);
        index.data.remove(&id);
    }
}

pub fn clear<'a>(index: &'a mut Index) {
    // simply assign a new tree and data because traversing the nodes to perform removal is the only alternative.
    // Kiddo provides only basic removal. See more: https://github.com/sdd/kiddo/issues/76
    index.tree = KdTree::new();
    index.data = HashMap::new();
}

pub fn size<'a>(index: &'a Index) -> usize {
    index.data.len()
}
