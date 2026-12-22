use super::tests::*;
use super::*;

fn collect_textures(
    textures_delta: &egui::TexturesDelta,
    textures: &mut std::collections::HashMap<egui::TextureId, RasterTexture>,
) {
    for (id, deltas) in &textures_delta.set {
        for delta in deltas {
            let egui::ImageData::Color(image) = &delta.image;
            let (pixels, width, height) = (image.pixels.clone(), image.size[0], image.size[1]);
            if let Some(pos) = delta.pos {
                if let Some(existing) = textures.get_mut(id) {
                    for row in 0..height {
                        for column in 0..width {
                            let x = pos[0] + column;
                            let y = pos[1] + row;
                            if x < existing.width && y < existing.height {
                                existing.pixels[y * existing.width + x] =
                                    pixels[row * width + column];
                            }
                        }
                    }
                }
            } else {
                textures.insert(
                    *id,
                    RasterTexture {
                        width,
                        height,
                        pixels,
                    },
                );
            }
        }
    }
}

fn rasterize(
    primitives: &[egui::ClippedPrimitive],
    textures: &std::collections::HashMap<egui::TextureId, RasterTexture>,
    width: usize,
    height: usize,
    background: Color32,
) -> Vec<u8> {
    let mut framebuffer = vec![background; width * height];
    let white = RasterTexture {
        width: 1,
        height: 1,
        pixels: vec![Color32::WHITE],
    };

    for clipped in primitives {
        let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
            continue;
        };
        let texture = textures.get(&mesh.texture_id).unwrap_or(&white);
        let clip = clipped.clip_rect;
        let clip_min_x = (clip.min.x.round() as i32).max(0) as usize;
        let clip_min_y = (clip.min.y.round() as i32).max(0) as usize;
        let clip_max_x = (clip.max.x.round() as i32).max(0) as usize;
        let clip_max_y = (clip.max.y.round() as i32).max(0) as usize;
        let clip_max_x = clip_max_x.min(width);
        let clip_max_y = clip_max_y.min(height);

        for triangle in mesh.indices.as_chunks::<3>().0 {
            let v0 = mesh.vertices[triangle[0] as usize];
            let v1 = mesh.vertices[triangle[1] as usize];
            let v2 = mesh.vertices[triangle[2] as usize];
            let x0 = v0.pos.x;
            let y0 = v0.pos.y;
            let x1 = v1.pos.x;
            let y1 = v1.pos.y;
            let x2 = v2.pos.x;
            let y2 = v2.pos.y;
            let denominator = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2);
            if denominator.abs() < 1e-6 {
                continue;
            }
            let min_x = x0.min(x1).min(x2).floor().max(clip_min_x as f32) as usize;
            let max_x = x0.max(x1).max(x2).ceil().min(clip_max_x as f32) as usize;
            let min_y = y0.min(y1).min(y2).floor().max(clip_min_y as f32) as usize;
            let max_y = y0.max(y1).max(y2).ceil().min(clip_max_y as f32) as usize;

            for py in min_y..max_y {
                for px in min_x..max_x {
                    let sample_x = px as f32 + 0.5;
                    let sample_y = py as f32 + 0.5;
                    let w0 =
                        ((y1 - y2) * (sample_x - x2) + (x2 - x1) * (sample_y - y2)) / denominator;
                    let w1 =
                        ((y2 - y0) * (sample_x - x2) + (x0 - x2) * (sample_y - y2)) / denominator;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -0.001 || w1 < -0.001 || w2 < -0.001 {
                        continue;
                    }
                    let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                    let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                    let tex_x = ((u * texture.width as f32) as isize)
                        .clamp(0, texture.width as isize - 1)
                        as usize;
                    let tex_y = ((v * texture.height as f32) as isize)
                        .clamp(0, texture.height as isize - 1)
                        as usize;
                    let texel = texture.pixels[tex_y * texture.width + tex_x];
                    let color = interpolate_color(v0.color, v1.color, v2.color, w0, w1, w2);
                    let alpha = (u32::from(color.a()) * u32::from(texel.a()) / 255) as u8;
                    if alpha == 0 {
                        continue;
                    }
                    // egui colours and font textures are premultiplied.
                    // Multiplying them and then compositing with
                    // `src + dst * (1 - a)` matches epaint's shader; using
                    // straight-alpha blending here would darken small text
                    // by an extra coverage factor and make the screenshots
                    // lie about the real editor contrast.
                    let source = Color32::from_rgba_premultiplied(
                        (u32::from(color.r()) * u32::from(texel.r()) / 255) as u8,
                        (u32::from(color.g()) * u32::from(texel.g()) / 255) as u8,
                        (u32::from(color.b()) * u32::from(texel.b()) / 255) as u8,
                        alpha,
                    );
                    let destination = framebuffer[py * width + px];
                    framebuffer[py * width + px] = blend(destination, source);
                }
            }
        }
    }

    let mut rgba = Vec::with_capacity(width * height * 4);
    for pixel in framebuffer {
        rgba.extend_from_slice(&[pixel.r(), pixel.g(), pixel.b(), 255]);
    }
    rgba
}

fn interpolate_color(a: Color32, b: Color32, c: Color32, wa: f32, wb: f32, wc: f32) -> Color32 {
    let channel = |x: u8, y: u8, z: u8| {
        (wa * f32::from(x) + wb * f32::from(y) + wc * f32::from(z))
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        channel(a.r(), b.r(), c.r()),
        channel(a.g(), b.g(), c.g()),
        channel(a.b(), b.b(), c.b()),
        channel(a.a(), b.a(), c.a()),
    )
}

fn blend(destination: Color32, source: Color32) -> Color32 {
    // Premultiplied-alpha over: src + dst * (1 - src.a).
    let inverse = 1.0 - f32::from(source.a()) / 255.0;
    let channel = |dst: u8, src: u8| {
        (f32::from(src) + f32::from(dst) * inverse)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        channel(destination.r(), source.r()),
        channel(destination.g(), source.g()),
        channel(destination.b(), source.b()),
    )
}

fn write_png(path: &std::path::Path, width: usize, height: usize, rgba: &[u8]) {
    let file = std::fs::File::create(path).expect("create screenshot");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(rgba).expect("png data");
}

fn realistic_snapshot() -> EditorSnapshot {
    let frequencies = crate::snapshot::graph_frequencies();
    let mut snapshot = EditorSnapshot::for_sample_rate(48_000);
    snapshot.status.state = ProfileRuntimeState::Loaded;
    snapshot.status.selection = ProfileSelection {
        mode: ProfileMode::Fixed,
        profile_id: Some("studio-room".to_string()),
    };
    snapshot.status.profile_id = Some("studio-room".to_string());
    snapshot.status.profile_name = Some("Studio room".to_string());
    snapshot.status.designed_sample_rate = Some(48_000);
    snapshot.corrects = true;
    snapshot.target_mode = TargetMode::Profile;
    snapshot.target_label = "Profile".to_string();
    snapshot.profiles = vec![
        crate::profile::ProfileListEntry {
            id: "studio-room".to_string(),
            name: "Studio room".to_string(),
        },
        crate::profile::ProfileListEntry {
            id: "headphones".to_string(),
            name: "Open-back headphones".to_string(),
        },
    ];
    snapshot.frequencies = frequencies.clone();
    snapshot.correction_db = frequencies
        .iter()
        .map(|frequency| {
            let log = frequency.log10();
            2.4 * (-((log - 2.9) / 0.5).powi(2)).exp()
                - 2.6 * (-((log - 1.75) / 0.35).powi(2)).exp()
                - 1.2 * (-((log - 4.0) / 0.6).powi(2)).exp()
        })
        .collect();
    snapshot.target_db = frequencies
        .iter()
        .map(|frequency| {
            let log = frequency.log10();
            5.8 * (-((log - 2.02) / 0.28).powi(2)).exp() - 2.2 * ((log - 3.0) / 1.3).max(0.0)
        })
        .collect();
    snapshot.result_db = snapshot
        .correction_db
        .iter()
        .zip(snapshot.target_db.iter())
        .map(|(correction, target)| correction + target)
        .collect();
    snapshot.max_boost_db = snapshot.result_db.iter().copied().fold(0.0_f32, f32::max);
    snapshot
}

#[test]
fn slider_fill_stays_inside_the_slider() {
    let (state, _commands) = test_state();
    let ctx = egui::Context::default();
    state.apply_style(&ctx);
    let mut rect = Rect::NOTHING;
    let mut value = 100.0_f32;
    let output = ctx.run_ui(egui::RawInput::default(), |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                rect = slider(
                    ui,
                    egui::Slider::new(&mut value, 0.0..=100.0).show_value(false),
                )
                .rect;
            });
    });
    assert!(rect.is_positive());
    for clipped in &output.shapes {
        let right = clipped.shape.visual_bounding_rect().right();
        assert!(right <= rect.right() + 4.0, "{right} past {rect:?}");
    }
    output.drop_without_applying_deltas();
}

#[test]
#[ignore = "writes a PNG artifact for visual review"]
fn render_headless_screenshot() {
    let dummy = DummyGui;
    let setter = ParamSetter::new(&dummy);
    for (name, appearance) in [
        // The picture on the website, in the look the plugin starts with.
        ("nf-plugin-editor-site", AppearanceSettings::default()),
        (
            "nf-plugin-editor-light",
            AppearanceSettings {
                accent: crate::theme::AccentPreset::Blue,
                contrast: 12.0,
                theme: ThemeMode::Light,
            },
        ),
        (
            "nf-plugin-editor-dark",
            AppearanceSettings {
                accent: crate::theme::AccentPreset::Blue,
                contrast: 12.0,
                theme: ThemeMode::Dark,
            },
        ),
    ] {
        for (suffix, width, height) in [("", 760.0_f32, 480.0_f32), ("-600x360", 600.0, 360.0)] {
            let (mut state, _commands) = test_state();
            state.params.set_appearance(appearance);
            state.appearance = appearance;
            state.applied_appearance = appearance;
            state.snapshot = Arc::new(Mutex::new(realistic_snapshot()));
            (state.meter_l, state.meter_r) = (0.32, 0.25);
            let snapshot = state.snapshot.lock().expect("snapshot").clone();
            let ctx = egui::Context::default();
            ctx.set_fonts(font_definitions());
            state.apply_style(&ctx);
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height))),
                ..Default::default()
            };
            if name == "nf-plugin-editor-site" {
                let screen = input.viewports.entry(input.viewport_id).or_default();
                screen.native_pixels_per_point = Some(2.0);
            }
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        draw_panel(ui, &mut state, &setter, &snapshot);
                    });
            });
            let pixels_per_point = output.pixels_per_point;
            let mut primitives = ctx.tessellate(output.shapes, pixels_per_point);
            for clipped in &mut primitives {
                clipped.clip_rect = clipped.clip_rect * pixels_per_point;
                if let egui::epaint::Primitive::Mesh(mesh) = &mut clipped.primitive {
                    for vertex in &mut mesh.vertices {
                        vertex.pos = (vertex.pos.to_vec2() * pixels_per_point).to_pos2();
                    }
                }
            }
            let mut textures = std::collections::HashMap::new();
            collect_textures(&output.textures_delta, &mut textures);
            let pixel_width = (width * pixels_per_point).round() as usize;
            let pixel_height = (height * pixels_per_point).round() as usize;
            let theme = Theme::resolve(appearance);
            let rgba = rasterize(
                &primitives,
                &textures,
                pixel_width,
                pixel_height,
                theme.base,
            );
            let path = std::env::temp_dir().join(format!("{name}{suffix}.png"));
            write_png(&path, pixel_width, pixel_height, &rgba);
            assert!(path.is_file());
            eprintln!("wrote {}", path.display());
            output.textures_delta.clear();
        }
    }
}
