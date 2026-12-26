mod fixtures;

use crate::engine;
use crate::{EmbeddedResource, Resource};
use fixtures::*;
use rstest::*;

#[rstest]
fn it_indexes_embeddings(resource_fixture: Resource) {
    let index = engine::index(resource_fixture).unwrap();

    assert_eq!(index.tree.size(), 6);
}

#[rstest]
fn it_returns_vector_search_result(
    resource_fixture: Resource,
    question_fixture: [f32; 768],
    content_fixture: [&'static str; 6],
) {
    let index = engine::index(resource_fixture).unwrap();
    let query = engine::Query::Embeddings(question_fixture.to_vec());
    let result = engine::search(&index, &query, 6).unwrap();

    assert_eq!(result.get(0).unwrap().title, content_fixture[0]);
    assert_eq!(result.get(1).unwrap().title, content_fixture[1]);
    assert_eq!(result.get(2).unwrap().title, content_fixture[2]);
    assert_eq!(result.get(3).unwrap().title, content_fixture[4]);
    assert_eq!(result.get(4).unwrap().title, content_fixture[5]);
    assert_eq!(result.get(5).unwrap().title, content_fixture[3]);
}

#[rstest]
fn it_adds_embeddings_to_index(
    resource_fixture: Resource,
    content_fixture: [&'static str; 6],
    embedding_fixture: [[f32; 768]; 6],
) {
    let mut index = engine::index(resource_fixture).unwrap();
    let addition = Resource {
        embeddings: vec![EmbeddedResource {
            id: "5".to_owned(),
            title: content_fixture.get(5).unwrap().to_string(),
            url: "".to_owned(),
            embeddings: embedding_fixture[5].to_vec(),
        }],
    };

    engine::add(&mut index, &addition);
    assert_eq!(index.tree.size(), 7);
}

#[rstest]
fn it_removes_embeddings_from_index(
    resource_fixture: Resource,
    content_fixture: [&'static str; 6],
    embedding_fixture: [[f32; 768]; 6],
) {
    let mut index = engine::index(resource_fixture).unwrap();
    let target = Resource {
        embeddings: vec![EmbeddedResource {
            id: "1".to_owned(),
            title: content_fixture.get(1).unwrap().to_string(),
            url: "".to_owned(),
            embeddings: embedding_fixture[1].to_vec(),
        }],
    };

    engine::remove(&mut index, &target);
    assert_eq!(index.tree.size(), 5);
}

#[rstest]
fn it_clears_all_embeddings_from_index(resource_fixture: Resource) {
    let mut index = engine::index(resource_fixture).unwrap();
    assert_eq!(index.tree.size(), 6);
    assert_eq!(index.data.len(), 6);

    engine::clear(&mut index);
    assert_eq!(index.tree.size(), 0);
    assert_eq!(index.data.len(), 0);
}

#[rstest]
fn it_returns_the_size_of_index(resource_fixture: Resource) {
    let index = engine::index(resource_fixture).unwrap();
    assert_eq!(index.tree.size(), 6);
    assert_eq!(index.data.len(), 6);
    assert_eq!(engine::size(&index), 6);
}

#[test]
fn pad_embedding_copies_pads_and_truncates() {
    let short = vec![1.0f32, -2.5, 3.25];
    let padded = engine::engine::pad_embedding(&short);
    assert_eq!(&padded[..3], &[1.0, -2.5, 3.25]);
    assert!(padded[3..].iter().all(|&v| v == 0.0));

    let long: Vec<f32> = (0..800).map(|i| i as f32).collect();
    let truncated = engine::engine::pad_embedding(&long);
    assert_eq!(truncated[0], 0.0);
    assert_eq!(truncated[767], 767.0);
}

#[test]
fn squared_euclidean_768_matches_reference() {
    let zeros = [0.0f32; 768];
    assert_eq!(engine::engine::squared_euclidean_768(&zeros, &zeros), 0.0);
    assert_eq!(
        engine::engine::squared_euclidean_768_scalar(&zeros, &zeros),
        0.0
    );

    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next_f32 = || {
        seed ^= seed >> 12;
        seed ^= seed << 25;
        seed ^= seed >> 27;
        let u = (seed.wrapping_mul(2685821657736338717u64) >> 40) as f32;
        (u / 16777216.0) * 2.0 - 1.0
    };

    for _ in 0..256 {
        let mut a = [0.0f32; 768];
        let mut b = [0.0f32; 768];
        for i in 0..768 {
            a[i] = next_f32();
            b[i] = next_f32();
        }
        let ref_f64: f64 = a
            .iter()
            .zip(b.iter())
            .map(|(&x, &y)| {
                let d = (x as f64) - (y as f64);
                d * d
            })
            .sum();
        let ref_f32 = ref_f64 as f32;
        let fast = engine::engine::squared_euclidean_768(&a, &b);
        let scalar = engine::engine::squared_euclidean_768_scalar(&a, &b);
        let ulp_fast = (fast.to_bits() as i32 - ref_f32.to_bits() as i32).abs();
        let ulp_scalar = (scalar.to_bits() as i32 - ref_f32.to_bits() as i32).abs();
        assert!(
            ulp_fast <= 8,
            "fast={} ref={} ulp_fast={}",
            fast,
            ref_f32,
            ulp_fast
        );
        assert!(
            ulp_scalar <= 16,
            "scalar={} ref={} ulp_scalar={}",
            scalar,
            ref_f32,
            ulp_scalar
        );
    }
}
