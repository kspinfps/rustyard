use super::*;

impl Run {
    pub(super) fn reveal(&mut self, app: &mut Rustyard, screen: &str) -> Result<(), String> {
        let Some(label) = self.opts.capture.clone() else {
            return Ok(());
        };
        let target = self
            .geometry
            .target(&label, self.opts.occurrence, self.opts.parent.unwrap_or(0))?;
        self.reveal_target(app, screen, &label, target, &format!("focus-{screen}"))
    }

    pub(super) fn reveal_target(
        &mut self,
        app: &mut Rustyard,
        screen: &str,
        label: &str,
        (bounds, clip): (Rectangle, Rectangle),
        frame: &str,
    ) -> Result<(), String> {
        if bounds.is_within(&clip.expand(0.5)) {
            return Ok(());
        }
        let y = clip.center_y() - bounds.center_y();
        let delta = mouse::ScrollDelta::Pixels { x: 0., y };
        self.log(json!({"reveal": label, "scroll": -y}))?;
        self.events(
            app,
            clip.center(),
            [Event::Mouse(mouse::Event::WheelScrolled { delta })],
        )?;
        self.step(app, screen, frame)
    }

    pub(super) fn crop(&self, label: &str) -> Result<(), String> {
        let (bounds, clip) = self
            .geometry
            .target(label, self.opts.occurrence, self.opts.parent.unwrap_or(0))?;
        if !bounds.is_within(&clip.expand(0.5)) {
            return Err(format!(
                "capture {label:?}: label is clipped or outside the viewport after scrolling"
            ));
        }
        let frame = self.frames.last().ok_or("no frame to capture")?;
        let image = ::image::open(self.out.join(format!("{frame}.png")))
            .map_err(|e| e.to_string())?
            .into_rgba8();
        let margin = f32::from(self.opts.padding.unwrap_or(6));
        let [x, y, w, h] = pixel_bounds(bounds.expand(margin), self.opts.scale, image.dimensions())?;
        let path = self.out.join("capture.png");
        let mut file = BufWriter::new(fs::File::create_new(&path).map_err(|e| format!("{}: {e}", path.display()))?);
        ::image::imageops::crop_imm(&image, x, y, w, h)
            .to_image()
            .write_to(&mut file, ::image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        let result = json!({"label":label, "frame":frame, "png":path,
            "bounds":[bounds.x,bounds.y,bounds.width,bounds.height], "pixels":[x,y,w,h],
            "parent":self.opts.parent.unwrap_or(0), "occurrence":self.opts.occurrence.unwrap_or(1), "padding":margin});
        write_json(self.out.join("capture.json"), &result)?;
        println!("Capture: {}", path.display());
        Ok(())
    }
}

fn pixel_bounds(rect: Rectangle, scale: f32, (width, height): (u32, u32)) -> Result<[u32; 4], String> {
    let x = (rect.x * scale).floor() as u32;
    let y = (rect.y * scale).floor() as u32;
    let right = (((rect.x + rect.width) * scale).ceil() as u32).min(width);
    let bottom = (((rect.y + rect.height) * scale).ceil() as u32).min(height);
    if x >= right || y >= bottom {
        return Err("capture does not intersect the frame".into());
    }
    Ok([x, y, right - x, bottom - y])
}

#[test]
fn scaled_crops_round_out_and_stop_at_the_window_edges() {
    let bounds = Rectangle::new(Point::new(-1., 3.5), Size::new(21.25, 30.));
    assert_eq!(pixel_bounds(bounds, 1.5, (90, 40)).unwrap(), [0, 5, 31, 35]);
    assert!(pixel_bounds(bounds, 1.5, (90, 4)).is_err());
}

#[test]
fn capture_options_need_a_screen_and_a_nonempty_label() {
    for args in [
        vec!["--capture", "Theme"],
        vec!["--screen", "settings", "--capture", ""],
        vec!["--screen", "settings", "--parent", "1"],
        vec!["--screen", "settings", "--padding", "0"],
        vec!["--screen", "settings", "--capture", "Theme", "--occurrence", "0"],
    ] {
        assert!(Options::try_parse_from(std::iter::once("gui-preview").chain(args)).is_err());
    }
}
