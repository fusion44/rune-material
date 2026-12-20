//! Material 3 page transitions and matched container transforms.
//!
//! [`PageTransition::apply`] configures an already-keyed page with Rune's
//! presence transition for one Material motion pattern. [`container_transform`]
//! marks the two endpoints of a container transform with one matched geometry
//! id, so Rune flies the arriving element between their measured rectangles.

use std::time::Duration;

use rune::{Anim, AnimExt, Curve, Easing, El, Transition};

use crate::Theme;

/// Shared-axis travel in points (Material's 30 dp step).
const SHARED_AXIS_DISTANCE: f32 = 30.0;
/// Portion of a transition spent fading out before fading in (Material's 30/70 split).
const STAGED_FADE: f32 = 0.35;
/// Depth scale for shared-axis Z travel.
const SHARED_AXIS_NEAR: f32 = 0.8;
const SHARED_AXIS_FAR: f32 = 1.1;
/// Fade-through scales only the arriving page.
const FADE_THROUGH_SCALE: f32 = 0.92;

/// Material motion pattern for a page change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageTransition {
    /// Incoming and outgoing pages travel in opposite directions on X.
    SharedAxisX,
    /// Incoming and outgoing pages travel in opposite directions on Y.
    SharedAxisY,
    /// Incoming pages grow from 80% (or shrink from 110% in reverse) while
    /// outgoing pages scale away in the opposite direction.
    SharedAxisZ,
    /// The outgoing page fades out first, then the incoming page fades and
    /// scales in. Used for unrelated destinations.
    FadeThrough,
    /// A plain crossfade with no travel or scale. Used for replacements.
    Fade,
}

struct TransitionPlan {
    transition: Transition,
    enter: Anim,
    exit: Anim,
}

fn seconds(duration: Duration) -> f32 {
    duration.as_secs_f32()
}

fn tween(duration: Duration, easing: Easing) -> Anim {
    Curve::tween(seconds(duration), easing).into()
}

/// Shared-axis pages slide and scale for the full duration while fading in
/// during the last 65% and fading out during the first 35%.
fn staged_fades(mut transition: Transition) -> Transition {
    transition.insertion.opacity_window = (STAGED_FADE, 1.0);
    transition.removal.opacity_window = (1.0 - STAGED_FADE, 1.0);
    transition
}

impl PageTransition {
    fn plan(self, theme: &Theme, reverse: bool, reduced: bool) -> TransitionPlan {
        let motion = theme.motion;
        if reduced {
            let fade = tween(motion.short3, motion.standard);
            return TransitionPlan {
                transition: Transition::opacity(),
                enter: fade,
                exit: fade,
            };
        }
        match self {
            Self::SharedAxisX => {
                let distance = if reverse {
                    -SHARED_AXIS_DISTANCE
                } else {
                    SHARED_AXIS_DISTANCE
                };
                let transition = staged_fades(Transition::asymmetric(
                    Transition::offset(distance, 0.0).combined(Transition::opacity()),
                    Transition::offset(-distance, 0.0).combined(Transition::opacity()),
                ));
                let curve = tween(motion.medium2, motion.legacy);
                TransitionPlan {
                    transition,
                    enter: curve,
                    exit: curve,
                }
            }
            Self::SharedAxisY => {
                let distance = if reverse {
                    -SHARED_AXIS_DISTANCE
                } else {
                    SHARED_AXIS_DISTANCE
                };
                let transition = staged_fades(Transition::asymmetric(
                    Transition::offset(0.0, distance).combined(Transition::opacity()),
                    Transition::offset(0.0, -distance).combined(Transition::opacity()),
                ));
                let curve = tween(motion.medium2, motion.legacy);
                TransitionPlan {
                    transition,
                    enter: curve,
                    exit: curve,
                }
            }
            Self::SharedAxisZ => {
                let (enter_scale, exit_scale) = if reverse {
                    (SHARED_AXIS_FAR, SHARED_AXIS_NEAR)
                } else {
                    (SHARED_AXIS_NEAR, SHARED_AXIS_FAR)
                };
                let transition = staged_fades(Transition::asymmetric(
                    Transition::scale(enter_scale).combined(Transition::opacity()),
                    Transition::scale(exit_scale).combined(Transition::opacity()),
                ))
                .allow_small_scale();
                let curve = tween(motion.medium2, motion.legacy);
                TransitionPlan {
                    transition,
                    enter: curve,
                    exit: curve,
                }
            }
            Self::FadeThrough => {
                let total = seconds(motion.medium2);
                let outgoing = total * STAGED_FADE;
                let incoming = total - outgoing;
                let enter =
                    Anim::from(Curve::tween(incoming, motion.legacy_decelerate)).delay(outgoing);
                let exit = Anim::from(Curve::tween(outgoing, motion.legacy_accelerate));
                let transition = Transition::asymmetric(
                    Transition::scale(FADE_THROUGH_SCALE).combined(Transition::opacity()),
                    Transition::opacity(),
                );
                TransitionPlan {
                    transition,
                    enter,
                    exit,
                }
            }
            Self::Fade => {
                let enter = tween(motion.short3, motion.legacy_decelerate);
                let exit = tween(motion.short2, motion.legacy_accelerate);
                TransitionPlan {
                    transition: Transition::opacity(),
                    enter,
                    exit,
                }
            }
        }
    }

    /// Configure an already-keyed page with this Material transition. Rune
    /// plays it when that page's key mounts or leaves. `reverse` flips the
    /// shared-axis travel and depth scaling; `reduced` replaces all movement
    /// with a short crossfade.
    pub fn apply(self, page: El, theme: &Theme, reverse: bool, reduced: bool) -> El {
        let plan = self.plan(theme, reverse, reduced);
        page.transition(plan.transition)
            .transition_motion(plan.enter, plan.exit)
    }

    /// Exit transition and curve for the departing page, ready for
    /// [`El::child_exit`] and [`El::child_exit_motion`] on the stable parent
    /// that owns the page slot. Use this when the departing page's last render
    /// cannot know the current navigation's direction or reduced setting.
    pub fn exit(self, theme: &Theme, reverse: bool, reduced: bool) -> (Transition, Anim) {
        let plan = self.plan(theme, reverse, reduced);
        (plan.transition, plan.exit)
    }
}

/// Mark `element` as one endpoint of a Material container transform. Give the
/// outgoing and incoming elements the same `id`; Rune's matched geometry flies
/// the arriving element from the measured source rectangle to its destination.
///
/// Entering flights expand over `long2` and returning flights collapse over
/// `medium4`, both on the emphasized curve. Under reduced motion the element
/// uses a short fade instead and no matched flight starts.
pub fn container_transform(
    element: El,
    id: impl Into<String>,
    theme: &Theme,
    reverse: bool,
    reduced: bool,
) -> El {
    let motion = theme.motion;
    if reduced {
        let fade = tween(motion.short3, motion.standard);
        return element
            .transition(Transition::opacity())
            .transition_motion(fade, fade);
    }
    let duration = if reverse {
        motion.medium4
    } else {
        motion.long2
    };
    element
        .matched(id)
        .matched_motion(Curve::tween(seconds(duration), motion.emphasized))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Color, Cx, ElementInfo, Env, Runtime, col};

    #[derive(Clone, Copy)]
    struct State {
        theme: Theme,
        page: u8,
        transition: PageTransition,
        reverse: bool,
        reduced: bool,
    }

    fn page_view(s: &State, _: &mut Cx<State>) -> El {
        let key = if s.page == 0 { "page-a" } else { "page-b" };
        let page = col().key(key).size(200.0, 120.0).fill(Color::WHITE);
        let page = s.transition.apply(page, &s.theme, s.reverse, s.reduced);
        col().size(320.0, 200.0).child(page)
    }

    fn runtime(transition: PageTransition, reverse: bool, reduced: bool) -> Runtime<State> {
        let state = State {
            theme: Theme::light(),
            page: 0,
            transition,
            reverse,
            reduced,
        };
        let mut rt = Runtime::new(state, page_view, (320.0, 200.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    fn switch(rt: &mut Runtime<State>) {
        rt.update(|s, tx| {
            s.page = 1;
            tx.animated();
        });
        rt.frame(0.0);
    }

    fn info<S>(rt: &Runtime<S>, key: &str) -> Option<ElementInfo> {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
    }

    fn between(value: f32, low: f32, high: f32) -> bool {
        (low..high).contains(&value)
    }

    #[test]
    fn shared_axis_translates_opposite_forward_and_reverse() {
        for transition in [PageTransition::SharedAxisX, PageTransition::SharedAxisY] {
            let axis = if transition == PageTransition::SharedAxisX {
                0
            } else {
                1
            };
            for reverse in [false, true] {
                let mut rt = runtime(transition, reverse, false);
                switch(&mut rt);
                let dir = if reverse { -1.0 } else { 1.0 };

                let old = info(&rt, "page-a").expect("outgoing page");
                let new = info(&rt, "page-b").expect("incoming page");
                assert!(old.exiting);
                assert!(old.rect[axis].abs() < 0.5);
                assert!((old.opacity - 1.0).abs() < 0.01);
                assert!((new.rect[axis] - dir * SHARED_AXIS_DISTANCE).abs() < 0.5);
                assert!(new.opacity < 0.01);
                assert!((new.scale - 1.0).abs() < 0.001);

                rt.frame(0.05);
                let old = info(&rt, "page-a").unwrap();
                let new = info(&rt, "page-b").unwrap();
                assert!(
                    old.rect[axis] * dir < 0.0,
                    "{transition:?} reverse={reverse}: old {:.2}",
                    old.rect[axis]
                );
                assert!(
                    between(new.rect[axis] * dir, 0.0, SHARED_AXIS_DISTANCE),
                    "{transition:?} reverse={reverse}: new {:.2}",
                    new.rect[axis]
                );
                assert!(between(old.opacity, 0.0, 1.0));
                assert!(
                    new.opacity < 0.01,
                    "incoming waits out the staged fade: {}",
                    new.opacity
                );
                assert!(old.moving && new.moving);

                rt.frame(0.1);
                assert!(info(&rt, "page-a").is_none_or(|old| old.opacity < 0.01));
                let new = info(&rt, "page-b").unwrap();
                assert!(
                    between(new.opacity, 0.05, 0.95),
                    "incoming fades in: {}",
                    new.opacity
                );
                assert!(between(new.rect[axis] * dir, 0.0, 20.0));

                rt.frame(0.2);
                assert!(
                    info(&rt, "page-a").is_none(),
                    "outgoing unmounts after settling"
                );
                let new = info(&rt, "page-b").unwrap();
                assert!(new.rect[axis].abs() < 0.1, "incoming lands: {:?}", new.rect);
                assert!((new.rect[2] - 200.0).abs() < 0.1 && (new.rect[3] - 120.0).abs() < 0.1);
                assert!(new.opacity > 0.999);
                assert!((new.scale - 1.0).abs() < 0.001);
                assert!(!new.moving);
            }
        }
    }

    #[test]
    fn shared_axis_z_scales_forward_and_reverse() {
        for reverse in [false, true] {
            let mut rt = runtime(PageTransition::SharedAxisZ, reverse, false);
            switch(&mut rt);
            let (enter_scale, exit_scale) = if reverse {
                (SHARED_AXIS_FAR, SHARED_AXIS_NEAR)
            } else {
                (SHARED_AXIS_NEAR, SHARED_AXIS_FAR)
            };
            let enter_lo = enter_scale.min(1.0);
            let enter_hi = enter_scale.max(1.0);
            let exit_lo = exit_scale.min(1.0);
            let exit_hi = exit_scale.max(1.0);

            let old = info(&rt, "page-a").expect("outgoing page");
            let new = info(&rt, "page-b").expect("incoming page");
            assert!(
                (new.scale - enter_scale).abs() < 0.01,
                "reverse={reverse}: starts at {}",
                new.scale
            );
            assert!(new.opacity < 0.01);
            assert!((old.scale - 1.0).abs() < 0.01);
            assert!((old.opacity - 1.0).abs() < 0.01);

            rt.frame(0.05);
            let old = info(&rt, "page-a").unwrap();
            let new = info(&rt, "page-b").unwrap();
            assert!(
                between(new.scale, enter_lo, enter_hi),
                "incoming starts moving: {}",
                new.scale
            );
            assert!(
                between(old.scale, exit_lo, exit_hi),
                "outgoing starts moving: {}",
                old.scale
            );
            assert!(between(old.opacity, 0.0, 1.0));
            assert!(new.opacity < 0.01);
            assert!(old.moving && new.moving);

            rt.frame(0.1);
            assert!(info(&rt, "page-a").is_none_or(|old| old.opacity < 0.01));
            let new = info(&rt, "page-b").unwrap();
            assert!(
                between(new.scale, enter_lo + 0.005, enter_hi - 0.005),
                "incoming mid scale: {}",
                new.scale
            );
            assert!(
                between(new.opacity, 0.05, 0.95),
                "incoming fades in: {}",
                new.opacity
            );
            rt.frame(0.2);
            assert!(
                info(&rt, "page-a").is_none(),
                "outgoing unmounts after settling"
            );
            let new = info(&rt, "page-b").unwrap();
            assert!((new.scale - 1.0).abs() < 0.001);
            assert!(new.opacity > 0.999);
            assert!(!new.moving);
        }
    }

    #[test]
    fn fade_through_fades_out_then_scales_and_fades_in() {
        let mut rt = runtime(PageTransition::FadeThrough, false, false);
        switch(&mut rt);

        let old = info(&rt, "page-a").expect("outgoing page");
        let new = info(&rt, "page-b").expect("incoming page");
        assert!(old.opacity > 0.99);
        assert!((old.scale - 1.0).abs() < 0.001);
        assert!(new.opacity < 0.01);
        assert!((new.scale - FADE_THROUGH_SCALE).abs() < 0.005);

        rt.frame(0.05);
        let old = info(&rt, "page-a").unwrap();
        let new = info(&rt, "page-b").unwrap();
        assert!(
            between(old.opacity, 0.02, 0.98),
            "outgoing fades first: {}",
            old.opacity
        );
        assert!((old.scale - 1.0).abs() < 0.001, "outgoing does not scale");
        assert!(
            new.opacity < 0.01,
            "incoming waits for the outgoing fade: {}",
            new.opacity
        );
        assert!(
            (new.scale - FADE_THROUGH_SCALE).abs() < 0.005,
            "incoming holds: {}",
            new.scale
        );

        rt.frame(0.09);
        assert!(
            info(&rt, "page-a").is_none(),
            "outgoing unmounts after its third of the duration"
        );
        let new = info(&rt, "page-b").unwrap();
        assert!(
            between(new.opacity, 0.02, 0.95),
            "incoming fades second: {}",
            new.opacity
        );
        assert!(
            between(new.scale, FADE_THROUGH_SCALE + 0.002, 1.0),
            "incoming scales up: {}",
            new.scale
        );
        assert!(new.moving);

        rt.frame(0.19);
        let new = info(&rt, "page-b").unwrap();
        assert!((new.scale - 1.0).abs() < 0.001);
        assert!(new.opacity > 0.999);
        assert!(!new.moving);
    }

    #[test]
    fn fade_crossfades_without_travel_or_scale() {
        let mut rt = runtime(PageTransition::Fade, false, false);
        switch(&mut rt);
        rt.frame(0.05);
        let old = info(&rt, "page-a").unwrap();
        let new = info(&rt, "page-b").unwrap();
        assert!(between(old.opacity, 0.0, 1.0));
        assert!(between(new.opacity, 0.0, 1.0));
        for page in [&old, &new] {
            assert!(
                page.rect[0].abs() < 0.1 && page.rect[1].abs() < 0.1,
                "no travel: {:?}",
                page.rect
            );
            assert!((page.scale - 1.0).abs() < 0.001);
            assert!(page.moving);
        }

        rt.frame(0.08);
        assert!(
            info(&rt, "page-a").is_none(),
            "outgoing fade ends on short2"
        );
        let new = info(&rt, "page-b").unwrap();
        assert!(new.moving, "incoming fade still runs through short3");
        assert!(new.rect[0].abs() < 0.1 && new.rect[1].abs() < 0.1);
        assert!((new.scale - 1.0).abs() < 0.001);

        rt.frame(0.07);
        let new = info(&rt, "page-b").unwrap();
        assert!(new.opacity > 0.999);
        assert!(!new.moving);
    }

    #[test]
    fn reduced_motion_uses_short_fades_without_travel_or_scale() {
        let variants = [
            PageTransition::SharedAxisX,
            PageTransition::SharedAxisY,
            PageTransition::SharedAxisZ,
            PageTransition::FadeThrough,
            PageTransition::Fade,
        ];
        for transition in variants {
            for reverse in [false, true] {
                let mut rt = runtime(transition, reverse, true);
                switch(&mut rt);
                let old = info(&rt, "page-a").expect("outgoing page");
                let new = info(&rt, "page-b").expect("incoming page");
                for page in [&old, &new] {
                    assert!(
                        page.rect[0].abs() < 0.1 && page.rect[1].abs() < 0.1,
                        "{transition:?} reverse={reverse}: no travel: {:?}",
                        page.rect
                    );
                    assert!(
                        (page.scale - 1.0).abs() < 0.001,
                        "{transition:?}: no scale: {}",
                        page.scale
                    );
                }
                assert!(old.opacity > 0.99);
                assert!(new.opacity < 0.01);

                rt.frame(0.05);
                let old = info(&rt, "page-a").unwrap();
                let new = info(&rt, "page-b").unwrap();
                for page in [&old, &new] {
                    assert!(page.rect[0].abs() < 0.1 && page.rect[1].abs() < 0.1);
                    assert!((page.scale - 1.0).abs() < 0.001);
                    assert!(
                        between(page.opacity, 0.0, 1.0),
                        "{transition:?}: fade only: {}",
                        page.opacity
                    );
                }

                rt.frame(0.13);
                assert!(info(&rt, "page-a").is_none());
                let new = info(&rt, "page-b").unwrap();
                assert!(new.opacity > 0.999);
                assert!((new.scale - 1.0).abs() < 0.001);
                assert!(new.rect[0].abs() < 0.1 && new.rect[1].abs() < 0.1);
                assert!(!new.moving);
            }
        }
    }

    #[test]
    fn runtime_reduced_motion_keeps_pages_in_place() {
        let mut rt = runtime(PageTransition::SharedAxisZ, false, false);
        rt.set_system_reduced_motion(true);
        switch(&mut rt);
        rt.frame(0.05);
        let old = info(&rt, "page-a").expect("outgoing page");
        let new = info(&rt, "page-b").expect("incoming page");
        for page in [&old, &new] {
            assert!(
                page.rect[0].abs() < 0.1 && page.rect[1].abs() < 0.1,
                "{:?}",
                page.rect
            );
            assert!((page.scale - 1.0).abs() < 0.001, "{}", page.scale);
        }
    }

    #[derive(Clone, Copy)]
    struct FlightState {
        theme: Theme,
        detail: bool,
        reverse: bool,
        reduced: bool,
    }

    fn flight_view(s: &FlightState, _: &mut Cx<FlightState>) -> El {
        let page = if s.detail {
            col()
                .key("detail")
                .absolute(40.0, 0.0)
                .size(260.0, 140.0)
                .fill(Color::WHITE)
        } else {
            col()
                .key("card")
                .absolute(0.0, 0.0)
                .size(120.0, 60.0)
                .fill(Color::WHITE)
        };
        let page = container_transform(page, "project", &s.theme, s.reverse, s.reduced);
        col().size(400.0, 240.0).child(page)
    }

    fn flight_runtime(detail: bool, reverse: bool, reduced: bool) -> Runtime<FlightState> {
        let state = FlightState {
            theme: Theme::light(),
            detail,
            reverse,
            reduced,
        };
        let mut rt = Runtime::new(state, flight_view, (400.0, 240.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    #[test]
    fn container_transform_flies_forward_and_returns_over_material_tokens() {
        let mut rt = flight_runtime(false, false, false);
        rt.update(|s, tx| {
            s.detail = true;
            tx.animated();
        });
        rt.frame(0.0);
        let handovers = rt.matched_handovers();
        assert_eq!(handovers.len(), 1, "{handovers:?}");
        assert!(handovers[0].from_rect[0].abs() < 0.5);
        assert!(handovers[0].from_rect[1].abs() < 0.5);
        assert!((handovers[0].from_rect[2] - 120.0).abs() < 0.5);
        assert!((handovers[0].from_rect[3] - 60.0).abs() < 0.5);
        assert!(
            info(&rt, "card").is_none(),
            "source leaves when the flight starts"
        );
        let start = info(&rt, "detail").expect("arriving page");
        assert!(start.moving);
        assert!(
            start.rect[0].abs() < 1.0 && between(start.rect[2], 110.0, 130.0),
            "starts at source: {:?}",
            start.rect
        );

        rt.frame(0.25);
        let mid = info(&rt, "detail").unwrap();
        assert!(mid.moving);
        assert!(
            between(mid.rect[0], 0.0, 40.0),
            "forward mid x: {}",
            mid.rect[0]
        );
        assert!(
            between(mid.rect[2], 130.0, 250.0),
            "forward mid width: {}",
            mid.rect[2]
        );

        rt.frame(0.17);
        let near = info(&rt, "detail").unwrap();
        assert!(near.moving, "forward flight lasts long2 (0.5 s)");

        rt.frame(0.1);
        assert!(info(&rt, "card").is_none());
        let landed = info(&rt, "detail").unwrap();
        assert!(
            (landed.rect[0] - 40.0).abs() < 0.5,
            "landed x: {:?}",
            landed.rect
        );
        assert!(
            (landed.rect[2] - 260.0).abs() < 0.5 && (landed.rect[3] - 140.0).abs() < 0.5,
            "landed size: {:?}",
            landed.rect
        );
        assert!(!landed.moving);

        let mut rt = flight_runtime(true, true, false);
        rt.update(|s, tx| {
            s.detail = false;
            tx.animated();
        });
        rt.frame(0.0);
        let handovers = rt.matched_handovers();
        assert_eq!(handovers.len(), 1, "{handovers:?}");
        assert!((handovers[0].from_rect[0] - 40.0).abs() < 0.5);
        assert!((handovers[0].from_rect[2] - 260.0).abs() < 0.5);
        let start = info(&rt, "card").expect("returning card");
        assert!(start.moving);
        assert!(
            (start.rect[0] - 40.0).abs() < 1.0 && start.rect[2] > 250.0,
            "starts at detail: {:?}",
            start.rect
        );

        rt.frame(0.2);
        let mid = info(&rt, "card").unwrap();
        assert!(mid.moving);
        assert!(
            between(mid.rect[0], 0.0, 40.0),
            "return mid x: {}",
            mid.rect[0]
        );
        assert!(
            between(mid.rect[2], 130.0, 250.0),
            "return mid width: {}",
            mid.rect[2]
        );

        rt.frame(0.25);
        let landed = info(&rt, "card").unwrap();
        assert!(landed.rect[0].abs() < 0.5, "returned x: {:?}", landed.rect);
        assert!(
            (landed.rect[2] - 120.0).abs() < 0.5 && (landed.rect[3] - 60.0).abs() < 0.5,
            "returned size: {:?}",
            landed.rect
        );
        assert!(!landed.moving);
    }

    #[test]
    fn container_transform_reduced_motion_skips_the_flight() {
        let mut rt = flight_runtime(false, false, true);
        rt.update(|s, tx| {
            s.detail = true;
            tx.animated();
        });
        rt.frame(0.0);
        assert!(
            rt.matched_handovers().is_empty(),
            "reduced motion skips matched geometry"
        );
        let detail = info(&rt, "detail").expect("arriving page");
        assert!(
            (detail.rect[0] - 40.0).abs() < 0.1,
            "lands in place: {:?}",
            detail.rect
        );
        assert!((detail.rect[2] - 260.0).abs() < 0.1 && (detail.rect[3] - 140.0).abs() < 0.1);

        let mut system = flight_runtime(false, false, false);
        system.set_system_reduced_motion(true);
        system.update(|s, tx| {
            s.detail = true;
            tx.animated();
        });
        system.frame(0.0);
        assert!(
            system.matched_handovers().is_empty(),
            "Rune Reduce Motion skips matched geometry"
        );
        let detail = info(&system, "detail").expect("arriving page");
        assert!(
            (detail.rect[0] - 40.0).abs() < 0.1 && (detail.rect[2] - 260.0).abs() < 0.1,
            "lands in place: {:?}",
            detail.rect
        );
    }
}
