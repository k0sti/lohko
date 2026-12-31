//! One live feed per picture, shared between nearby TVs and split-screen views.
use super::*;

const SIZE: (i32, i32) = (640, 360);

pub(super) struct Television {
    source: Renderer,
    watch: lohko_watch::Watch,
    last: Option<i64>,
}

impl Television {
    fn new(renderer: &Renderer) -> Result<Self, String> {
        let mut source = renderer.another_scene()?;
        source.set_studio(true)?;
        let watch = lohko_watch::world(&mut source);
        Ok(Self {
            source,
            watch,
            last: None,
        })
    }

    fn show(&mut self, renderer: &mut Renderer, seconds: f64, hour: f64) -> Result<(), String> {
        let frame = (seconds * 24.).floor() as i64;
        if self.last != Some(frame) {
            let pass = self
                .watch
                .broadcast(&mut self.source, SIZE, frame as f64 / 24., hour);
            renderer.update_display(&self.source, &pass, SIZE)?;
            self.last = Some(frame);
        }
        Ok(())
    }
}

impl Picture {
    pub(super) fn television(&mut self, app: &App, things: &mut [Thing], between: f64) -> bool {
        if !things.iter().any(|t| t.bend.is_display()) {
            return false;
        }
        let world = app.world();
        // The player's visual seconds wrap hourly. World ticks are shared
        // by the viewers and continue through the wrap and clock changes.
        let seconds = (world.now as f64 + between) / crate::app::STEPS_A_SECOND;
        let tree = &world.tree;
        let hour = tree
            .root()
            .and_then(|root| tree.get(root, "clock.hour"))
            .and_then(Value::number)
            .unwrap_or(9.5);
        let mut live = false;
        for thing in things.iter_mut().filter(|t| t.bend.is_display()) {
            let middle = thing.pose.transform_point3(lohko_watch::channel::CENTRE);
            let visible = self.eyes.iter().any(|eye| {
                let p = middle - eye.at();
                if p.length_squared() > 32. * 32. || p.dot(thing.pose.z_axis.truncate()) >= 0. {
                    return false;
                }
                let clip = eye.view * p.as_vec3().extend(1.);
                clip.w > 0.
                    && clip.x.abs() < clip.w + eye.view.row(0).truncate().length()
                    && clip.y.abs() < clip.w + eye.view.row(1).truncate().length()
            });
            if !visible {
                thing.bend = Bend::default();
                continue;
            }
            live = true;
        }
        if !live {
            return false;
        }
        let tv = self
            .tv
            .get_or_insert_with(|| Television::new(&self.renderer));
        if let Ok(screen) = tv
            && let Err(error) = screen.show(&mut self.renderer, seconds, hour)
        {
            *tv = Err(error);
        }
        if tv.is_err() {
            for thing in things.iter_mut().filter(|t| t.bend.is_display()) {
                thing.bend = Bend::default();
            }
            return false;
        }
        true
    }
}
