use super::testing::{ascii_stl, binary_stl, cube};
use super::*;

#[test]
fn load_reads_a_file_and_finds_its_format_by_content() {
    let dir = tempfile::tempdir().unwrap();
    // The extension is upper case and says nothing about the binary or ASCII form.
    let binary = dir.path().join("Cube.STL");
    std::fs::write(&binary, binary_stl(b"solid", &cube())).unwrap();
    let scene = load(&binary).unwrap();
    assert_eq!(
        (scene.format, scene.triangle_count()),
        (ModelFormat::Stl, 12)
    );

    let ascii = dir.path().join("cube.stl");
    std::fs::write(&ascii, ascii_stl(&cube())).unwrap();
    assert_eq!(load(&ascii).unwrap().vertex_count(), 24);

    // A `.obj` holding a PLY is a PLY.
    let ply = dir.path().join("mesh.obj");
    std::fs::write(
        &ply,
        "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\n\
         element face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n",
    )
    .unwrap();
    assert_eq!(load(&ply).unwrap().format, ModelFormat::Ply);
}

#[test]
fn load_reports_what_went_wrong() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        load(&dir.path().join("none.stl")),
        Err(ModelError::Io(_))
    ));
    let empty = dir.path().join("empty.stl");
    std::fs::write(&empty, b"").unwrap();
    assert!(matches!(load(&empty), Err(ModelError::Empty)));
    let unknown = dir.path().join("data.bin");
    std::fs::write(&unknown, b"\x00\x01\x02 not a model").unwrap();
    assert!(matches!(load(&unknown), Err(ModelError::Unsupported(_))));
}

#[test]
fn load_bytes_dispatches_on_the_given_format() {
    let scene = load_bytes(&binary_stl(b"", &cube()), ModelFormat::Stl, None).unwrap();
    assert_eq!(scene.up, UpAxis::Z);
    assert!(matches!(
        load_bytes(b"", ModelFormat::Obj, None),
        Err(ModelError::Empty)
    ));
}

#[test]
fn bounds_survive_coordinates_at_the_edge_of_f32() {
    let b = Bounds {
        min: [-f32::MAX; 3],
        max: [f32::MAX; 3],
    };
    assert_eq!(b.center(), [0.0; 3]);
    assert_eq!(b.radius(), f32::MAX);
    let b = Bounds {
        min: [f32::MAX / 2.0; 3],
        max: [f32::MAX; 3],
    };
    assert!(b.center().iter().all(|c| c.is_finite() && *c > 0.0));
    assert!(b.radius().is_finite());
    let b = Bounds {
        min: [1.0, 2.0, 3.0],
        max: [3.0, 6.0, 9.0],
    };
    assert_eq!(b.center(), [2.0, 4.0, 6.0]);
    assert!((b.radius() - 0.5 * 56.0f32.sqrt()).abs() < 1e-6);
}

mod layers {
    use super::*;
    use crate::model3d::testing::soup;
    use crate::model3d::{
        Material, ModelLayer, ModelLayers, Part, Relief, Shadow, Texture, TextureRef, TextureRole,
        TextureSource, Warning, Wrap,
    };

    fn scene(materials: Vec<Material>) -> Scene {
        let (vertices, indices) = soup(&cube());
        Scene {
            format: ModelFormat::Stl,
            parts: vec![Part {
                first_index: 0,
                index_count: indices.len() as u32,
                material: Some(0),
            }],
            bounds: Bounds::from_vertices(&vertices),
            vertices,
            indices,
            materials,
            textures: Vec::new(),
            up: UpAxis::Y,
            warnings: Vec::<Warning>::new(),
            vertex_colors: false,
            points: Vec::new(),
            cloud: Default::default(),
        }
    }

    fn reference(texture: u32) -> TextureRef {
        TextureRef {
            texture,
            transform: None,
        }
    }

    fn layers_of(m: Material) -> Vec<ModelLayer> {
        scene(vec![m]).layers().iter().collect()
    }

    #[test]
    fn a_bare_mesh_has_no_layer() {
        let bare = load_bytes(&binary_stl(&[0; 80], &cube()), ModelFormat::Stl, None).unwrap();
        assert_eq!(bare.layers(), ModelLayers::NONE);
        assert!(layers_of(Material::default()).is_empty());
    }

    #[test]
    fn each_layer_comes_from_what_the_material_says() {
        let white = Material::default();
        assert_eq!(
            layers_of(Material {
                base_color: [1.0, 0.5, 1.0, 1.0],
                ..white.clone()
            }),
            [ModelLayer::Color]
        );
        // Alpha alone is not a colour.
        assert!(
            layers_of(Material {
                base_color: [1.0, 1.0, 1.0, 0.5],
                ..white.clone()
            })
            .is_empty()
        );
        assert_eq!(
            layers_of(Material {
                base_color_texture: Some(reference(0)),
                ..white.clone()
            }),
            [ModelLayer::Color]
        );
        assert_eq!(
            layers_of(Material {
                relief: Some(Relief {
                    texture: reference(0),
                    scale: 1.0
                }),
                ..white.clone()
            }),
            [ModelLayer::Relief]
        );
        for metal in [
            Material {
                metallic: 0.2,
                ..white.clone()
            },
            Material {
                roughness: 0.9,
                ..white.clone()
            },
            Material {
                metal_texture: Some(reference(0)),
                ..white.clone()
            },
        ] {
            assert_eq!(layers_of(metal), [ModelLayer::Metal]);
        }
        assert_eq!(
            layers_of(Material {
                emissive: [0.0, 0.1, 0.0],
                ..white.clone()
            }),
            [ModelLayer::Glow]
        );
        assert_eq!(
            layers_of(Material {
                shadow: Some(Shadow {
                    texture: reference(0),
                    strength: 1.0
                }),
                ..white.clone()
            }),
            [ModelLayer::Shadows]
        );
    }

    #[test]
    fn vertex_colours_are_a_colour_layer_and_unlit_scenes_have_colour_and_glow_only() {
        let mut s = scene(vec![Material::default()]);
        s.vertex_colors = true;
        assert_eq!(s.layers(), ModelLayers::only(ModelLayer::Color));
        let unlit = Material {
            unlit: true,
            metallic: 1.0,
            emissive: [1.0; 3],
            relief: Some(Relief {
                texture: reference(0),
                scale: 1.0,
            }),
            ..Material::default()
        };
        assert_eq!(layers_of(unlit), [ModelLayer::Color, ModelLayer::Glow]);
    }

    #[test]
    fn the_layers_of_all_the_materials_add_up() {
        let a = Material {
            base_color: [0.2; 4],
            ..Material::default()
        };
        let b = Material {
            emissive: [1.0; 3],
            ..Material::default()
        };
        assert_eq!(
            scene(vec![a, b]).layers().iter().collect::<Vec<_>>(),
            [ModelLayer::Color, ModelLayer::Glow]
        );
    }

    #[test]
    fn what_each_texture_is_needed_for_follows_the_slots_that_use_it() {
        let png = |role| Texture {
            source: TextureSource::File("x.png".into()),
            wrap_s: Wrap::Repeat,
            wrap_t: Wrap::Repeat,
            role,
        };
        let mut s = scene(vec![Material {
            base_color_texture: Some(reference(0)),
            metal_texture: Some(reference(1)),
            shadow: Some(Shadow {
                texture: reference(1),
                strength: 1.0,
            }),
            glow_texture: Some(reference(2)),
            emissive: [1.0; 3],
            ..Material::default()
        }]);
        s.textures = vec![
            png(TextureRole::Color),
            png(TextureRole::Data),
            png(TextureRole::Glow),
            png(TextureRole::Color),
        ];
        let needs = s.texture_needs();
        let layers = |i: usize| needs[i].layers.iter().collect::<Vec<_>>();
        assert_eq!(layers(0), [ModelLayer::Color]);
        assert_eq!(layers(1), [ModelLayer::Metal, ModelLayer::Shadows]);
        assert_eq!(layers(2), [ModelLayer::Glow]);
        assert!(layers(3).is_empty(), "no material names it");
        // Needed when ANY of its layers is on.
        assert!(needs[1].is_needed(ModelLayers::only(ModelLayer::Shadows)));
        assert!(!needs[1].is_needed(ModelLayers::only(ModelLayer::Color)));
        assert!(!needs[3].is_needed(ModelLayers::ALL));
    }
}

mod needs {
    use super::*;
    use crate::model3d::{
        Material, ModelLayer, Relief, Shadow, Texture, TextureRef, TextureRole, TextureSource, Wrap,
    };

    fn scene_with(material: Material, textures: usize) -> Scene {
        let (vertices, indices) = crate::model3d::testing::soup(&cube());
        Scene {
            format: ModelFormat::Stl,
            parts: vec![crate::model3d::Part {
                first_index: 0,
                index_count: indices.len() as u32,
                material: Some(0),
            }],
            bounds: Bounds::from_vertices(&vertices),
            vertices,
            indices,
            materials: vec![material],
            textures: (0..textures)
                .map(|_| Texture {
                    source: TextureSource::File("x.png".into()),
                    wrap_s: Wrap::Repeat,
                    wrap_t: Wrap::Repeat,
                    role: TextureRole::Data,
                })
                .collect(),
            up: UpAxis::Y,
            warnings: Vec::new(),
            vertex_colors: false,
            points: Vec::new(),
            cloud: Default::default(),
        }
    }

    fn at(texture: u32) -> TextureRef {
        TextureRef {
            texture,
            transform: None,
        }
    }

    #[test]
    fn a_slot_that_shows_nothing_does_not_need_its_texture() {
        let m = Material {
            emissive: [0.0; 3],
            glow_texture: Some(at(0)),
            relief: Some(Relief {
                texture: at(1),
                scale: 0.0,
            }),
            shadow: Some(Shadow {
                texture: at(2),
                strength: 0.0,
            }),
            ..Material::default()
        };
        let s = scene_with(m, 3);
        assert!(s.texture_needs().iter().all(|n| n.layers.is_empty()));
        assert!(s.layers().is_empty());
        let m = Material {
            emissive: [0.0, 0.2, 0.0],
            glow_texture: Some(at(0)),
            relief: Some(Relief {
                texture: at(1),
                scale: 0.5,
            }),
            shadow: Some(Shadow {
                texture: at(2),
                strength: 0.1,
            }),
            ..Material::default()
        };
        let s = scene_with(m, 3);
        let needs = s.texture_needs();
        assert!(needs[0].layers.contains(ModelLayer::Glow));
        assert!(needs[1].layers.contains(ModelLayer::Relief));
        assert!(needs[2].layers.contains(ModelLayer::Shadows));
    }

    #[test]
    fn an_unlit_material_needs_its_colour_and_its_glow_only() {
        let m = Material {
            unlit: true,
            emissive: [1.0; 3],
            glow_texture: Some(at(0)),
            relief: Some(Relief {
                texture: at(1),
                scale: 1.0,
            }),
            ..Material::default()
        };
        let needs = scene_with(m, 2).texture_needs();
        assert!(needs[0].layers.contains(ModelLayer::Glow));
        assert!(needs[1].layers.is_empty());
    }
}
