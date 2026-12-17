//! The neural defender's network: a small MLP bundled with Orbiter (`data/neural-defender-v7`).
//! 232 observations, normalised by the meta file's mean and std and clipped, through two
//! 256-wide tanh layers to 43 logits in 7 heads, each head's choice the highest logit its mask
//! allows.
//!
//! `neural-defender-v7.json` has the dims, head sizes, feature names and `obs_clip`;
//! `neural-defender-v7.bin` the weights, float32 little endian: mean, std, W1, b1, W2, b2, W3,
//! b3, each W row-major with one row per output.

use std::sync::{Arc, OnceLock};

use super::neural_obs::{DIM, feature};

const META: &str = include_str!("../../data/neural-defender-v7.json");
const WEIGHTS: &[u8] = include_bytes!("../../data/neural-defender-v7.bin");

/// The heads, in order, with their sizes.
pub const HEADS: [usize; 7] = [7, 4, 15, 2, 7, 4, 4];
pub const STANCE: usize = 0;
pub const TARGET: usize = 1;
pub const ITEM: usize = 2;
pub const CONFIG: usize = 3;
pub const FORMATION: usize = 4;
pub const AMMO: usize = 5;
pub const FIRE: usize = 6;
/// All heads' logits, and the mask's length.
pub const OUT: usize = 43;

/// Each head's choices, as the meta file names them.
pub const CHOICES: [&[&str]; 7] = [
    &[
        "fight_orbit",
        "kite_450",
        "kite_650",
        "kite_800",
        "run_portal",
        "run_away",
        "logout",
    ],
    &["first_attacker", "lowest_hp", "nearest", "scored"],
    &[
        "none",
        "ish",
        "emp",
        "smb",
        "slow_mine",
        "damage_mine",
        "cloak",
        "leech",
        "ability",
        "mobility_ability",
        "pet_hp_link",
        "rocket_ric3",
        "rocket_k300m",
        "rocket_sp100x",
        "rocket_sr5",
    ],
    &["cfg1", "cfg2"],
    &[
        "dynamic", "pincer", "drill", "moth", "crab", "diamond", "heart",
    ],
    &["x1", "x4", "x4_rsb", "x4_rsb_sab"],
    &["normal", "fire_while_fleeing", "hold_lasers", "hold_all"],
];

/// The decision before the first one: fight in orbit, x4 with RSB.
pub const DEFAULT_ACT: [usize; 7] = [0, 0, 0, 0, 0, 2, 0];

/// Stance `s` runs (through a portal, away, or logging out) rather than fights.
pub fn is_run(stance: usize) -> bool {
    stance >= 4
}

/// Head `head`'s first logit.
pub fn offset(head: usize) -> usize {
    HEADS[..head].iter().sum()
}

/// A decision as the log says it.
pub fn describe(act: &[usize; 7]) -> String {
    let name = |h: usize| CHOICES[h].get(act[h]).copied().unwrap_or("?");
    format!(
        "{} target={} item={} cfg={} form={} ammo={} fire={}",
        name(STANCE),
        name(TARGET),
        name(ITEM),
        name(CONFIG),
        name(FORMATION),
        name(AMMO),
        name(FIRE)
    )
}

pub struct Model {
    hidden: usize,
    clip: f32,
    mean: Vec<f32>,
    std: Vec<f32>,
    w1: Vec<f32>,
    b1: Vec<f32>,
    w2: Vec<f32>,
    b2: Vec<f32>,
    w3: Vec<f32>,
    b3: Vec<f32>,
}

#[derive(serde::Deserialize)]
struct Meta {
    dim: usize,
    hidden: usize,
    heads: Vec<usize>,
    obs_clip: f32,
    floats: usize,
    features: Vec<String>,
}

impl Model {
    /// The model from the meta file's text and the weights' bytes, checked against the
    /// observation Orbiter builds (the same 232 features in the same order).
    pub fn parse(meta: &str, bin: &[u8]) -> Result<Self, String> {
        let meta: Meta = serde_json::from_str(meta).map_err(|e| format!("meta: {e}"))?;
        if meta.dim != DIM || meta.features.len() != DIM {
            return Err(format!("{} features, want {DIM}", meta.features.len()));
        }
        if let Some((i, name)) =
            (meta.features.iter().enumerate()).find(|(i, f)| **f != feature(*i))
        {
            return Err(format!("feature {i} is {name}, want {}", feature(i)));
        }
        if meta.heads != HEADS {
            return Err(format!("heads {:?}, want {HEADS:?}", meta.heads));
        }
        let h = meta.hidden;
        let need = 2 * DIM + h * DIM + h + h * h + h + OUT * h + OUT;
        if meta.floats != need || bin.len() != need * 4 {
            return Err(format!(
                "weights: {} floats, layout needs {need}",
                bin.len() / 4
            ));
        }
        let mut floats = bin
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let mut take = |n: usize| floats.by_ref().take(n).collect::<Vec<f32>>();
        Ok(Self {
            hidden: h,
            clip: meta.obs_clip,
            mean: take(DIM),
            std: take(DIM),
            w1: take(h * DIM),
            b1: take(h),
            w2: take(h * h),
            b2: take(h),
            w3: take(OUT * h),
            b3: take(OUT),
        })
    }

    /// The 43 logits for an observation: each value less its mean over its std (0 for a
    /// missing one), clipped; two tanh layers; the heads. Products in f32, sums in f64, as the
    /// reference runs it.
    pub fn logits(&self, obs: &[f32; DIM]) -> [f32; OUT] {
        let x: Vec<f32> = (0..DIM)
            .map(|i| {
                let v = if obs[i].is_nan() {
                    0.0
                } else {
                    (obs[i] - self.mean[i]) / self.std[i]
                };
                java_max(-self.clip, java_min(self.clip, v))
            })
            .collect();
        let a = layer(&self.w1, &self.b1, &x, self.hidden, true);
        let b = layer(&self.w2, &self.b2, &a, self.hidden, true);
        let out = layer(&self.w3, &self.b3, &b, OUT, false);
        let mut logits = [0.0; OUT];
        logits.copy_from_slice(&out);
        logits
    }

    /// Each head's choice for an observation under `mask`.
    pub fn act(&self, obs: &[f32; DIM], mask: &[bool; OUT]) -> [usize; 7] {
        argmax(&self.logits(obs), mask)
    }

    /// A model with these weights (tests).
    #[cfg(test)]
    pub fn with(hidden: usize, w1: Vec<f32>, w2: Vec<f32>, w3: Vec<f32>, b3: Vec<f32>) -> Self {
        Self {
            hidden,
            clip: 5.0,
            mean: vec![0.0; DIM],
            std: vec![1.0; DIM],
            w1,
            b1: vec![0.0; hidden],
            w2,
            b2: vec![0.0; hidden],
            w3,
            b3,
        }
    }
}

/// `Math.min` on floats: NaN if either is.
fn java_min(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else {
        a.min(b)
    }
}

fn java_max(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else {
        a.max(b)
    }
}

/// One dense layer: `rows` outputs of `w · x + b`, through tanh or not.
fn layer(w: &[f32], b: &[f32], x: &[f32], rows: usize, tanh: bool) -> Vec<f32> {
    let cols = x.len();
    (0..rows)
        .map(|i| {
            let row = &w[i * cols..(i + 1) * cols];
            let sum = (row.iter().zip(x)).fold(f64::from(b[i]), |s, (w, x)| s + f64::from(w * x));
            if tanh { sum.tanh() as f32 } else { sum as f32 }
        })
        .collect()
}

/// Each head's highest logit among those the mask allows (the first on a tie, the head's first
/// choice when it allows none).
pub fn argmax(logits: &[f32; OUT], mask: &[bool; OUT]) -> [usize; 7] {
    let mut act = [0; 7];
    let mut at = 0;
    for (h, &n) in HEADS.iter().enumerate() {
        let mut best: Option<usize> = None;
        for j in 0..n {
            if mask[at + j] && best.is_none_or(|b| logits[at + j] > logits[at + b]) {
                best = Some(j);
            }
        }
        act[h] = best.unwrap_or(0);
        at += n;
    }
    act
}

static SHARED: OnceLock<Option<Arc<Model>>> = OnceLock::new();

/// The bundled model, read on first use and kept; `None` (said once in the log) when it
/// doesn't fit the observation.
pub fn shared() -> Option<Arc<Model>> {
    SHARED
        .get_or_init(|| match Model::parse(META, WEIGHTS) {
            Ok(model) => {
                tracing::info!(
                    "pvp defense: neural model loaded: {DIM} -> {h} -> {h} -> {OUT}",
                    h = model.hidden
                );
                Some(Arc::new(model))
            }
            Err(e) => {
                tracing::warn!(
                    "pvp defense: neural model not loaded ({e}), PvP Defense stays rule-based"
                );
                None
            }
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A meta file for `hidden` and the weights' bytes from `floats`.
    fn meta(hidden: usize, floats: usize) -> String {
        serde_json::json!({
            "dim": DIM,
            "hidden": hidden,
            "heads": HEADS,
            "obs_clip": 5.0,
            "floats": floats,
            "features": (0..DIM).map(feature).collect::<Vec<_>>(),
        })
        .to_string()
    }

    fn bytes(v: &[f32]) -> Vec<u8> {
        v.iter().flat_map(|f| f.to_le_bytes()).collect()
    }

    #[test]
    fn heads_add_up() {
        assert_eq!(HEADS.iter().sum::<usize>(), OUT);
        assert_eq!(offset(STANCE), 0);
        assert_eq!(offset(CONFIG), 26);
        assert_eq!(offset(FIRE), 39);
        for (h, n) in HEADS.iter().enumerate() {
            assert_eq!(CHOICES[h].len(), *n);
        }
        assert!(!is_run(3) && is_run(4) && is_run(6));
    }

    #[test]
    fn parses_the_layout_and_refuses_another() {
        let h = 2;
        let n = 2 * DIM + h * DIM + h + h * h + h + OUT * h + OUT;
        let mut v = vec![0.0f32; n];
        v[..DIM].fill(1.0); // mean
        v[DIM..2 * DIM].fill(2.0); // std
        let model = Model::parse(&meta(h, n), &bytes(&v)).unwrap();
        assert_eq!(
            (model.mean[0], model.std[DIM - 1], model.hidden),
            (1.0, 2.0, 2)
        );
        assert!(Model::parse(&meta(h, n), &bytes(&v[1..])).is_err());
        let wrong = meta(h, n).replace("\"hp_pct\"", "\"hp\"");
        assert!(
            Model::parse(&wrong, &bytes(&v))
                .err()
                .unwrap()
                .contains("feature 0")
        );
    }

    /// One hidden unit reading feature 0, one reading feature 1; the stance's logits are
    /// `tanh(tanh(x0))` for fight_orbit and `tanh(tanh(x1))` for run_away.
    fn two_units() -> Model {
        let h = 2;
        let mut w1 = vec![0.0; h * DIM];
        w1[0] = 1.0;
        w1[DIM + 1] = 1.0;
        let w2 = vec![1.0, 0.0, 0.0, 1.0];
        let mut w3 = vec![0.0; OUT * h];
        w3[0] = 1.0; // fight_orbit <- unit 0
        w3[5 * h + 1] = 1.0; // run_away <- unit 1
        Model::with(h, w1, w2, w3, vec![0.0; OUT])
    }

    #[test]
    fn forward_pass_and_masked_argmax() {
        let model = two_units();
        let mut obs = [0.0f32; DIM];
        obs[0] = 0.5;
        obs[1] = 2.0;
        let logits = model.logits(&obs);
        assert!((logits[0] - 0.5f64.tanh().tanh() as f32).abs() < 1e-6);
        assert!((logits[5] - 2.0f64.tanh().tanh() as f32).abs() < 1e-6);
        let all = [true; OUT];
        assert_eq!(model.act(&obs, &all)[STANCE], 5);
        let mut mask = all;
        mask[5] = false;
        assert_eq!(model.act(&obs, &mask)[STANCE], 0);
        // A head with nothing allowed falls on its first choice.
        let mut none = all;
        none[offset(FIRE)..].fill(false);
        assert_eq!(model.act(&obs, &none)[FIRE], 0);
        // A missing value counts as the mean; a huge one is clipped to 5 std.
        obs[1] = f32::NAN;
        assert_eq!(model.logits(&obs)[5], 0.0);
        obs[1] = 1e9;
        assert!((model.logits(&obs)[5] - 5.0f64.tanh().tanh() as f32).abs() < 1e-6);
    }

    #[test]
    fn describes_a_decision() {
        assert_eq!(
            describe(&DEFAULT_ACT),
            "fight_orbit target=first_attacker item=none cfg=cfg1 form=dynamic ammo=x4_rsb fire=normal"
        );
    }

    /// The bundled model, on fixed observations, against an independent port of the same maths
    /// (a stdlib-only Python script reading the `.bin`); `--nocapture` prints the logits.
    #[test]
    fn bundled_model_matches_an_independent_port() {
        let model = shared().expect("the bundled model fits");
        for (name, obs) in check_vectors() {
            let logits = model.logits(&obs);
            let act = argmax(&logits, &[true; OUT]);
            let text: Vec<String> = logits.iter().map(|l| format!("{l:.6}")).collect();
            println!("{name} {act:?} {}", text.join(" "));
            let (want_act, want) = expected(name);
            assert_eq!(act, want_act, "{name}");
            for (i, (got, want)) in logits.iter().zip(want).enumerate() {
                assert!(
                    (got - want).abs() < 1e-4,
                    "{name} logit {i}: {got} vs {want}"
                );
            }
        }
    }

    /// What the Python port prints for each vector: every head's pick, all 43 logits.
    #[allow(clippy::excessive_precision)]
    fn expected(name: &str) -> ([usize; 7], &'static [f32]) {
        match name {
            "zeros" => (
                [4, 0, 1, 0, 5, 0, 2],
                &[
                    -11.417674, -16.900011, -0.090699, -13.369555, 19.997934, 14.263647, 16.800936,
                    2.059383, 1.455256, 0.910418, -4.634610, 3.420128, 8.423908, -1.562890,
                    -4.836520, 5.624921, -8.272857, 0.605400, -1.450250, -9.443610, 5.352314,
                    1.562243, 3.862931, 0.185011, -1.957192, -5.660149, 8.489343, -8.489951,
                    -1.600998, 3.358791, -2.304657, -1.243908, -0.652122, 4.854377, -1.196748,
                    3.413141, -2.266897, -0.480592, 0.252236, 1.878881, -6.321105, 3.833810,
                    1.050483,
                ],
            ),
            "nan" => (
                [4, 0, 11, 0, 3, 3, 2],
                &[
                    -15.220179, -8.647130, -4.022916, -6.821330, 20.558937, 18.042938, -6.218275,
                    1.307711, 0.559970, 0.409815, -1.020248, 1.977049, -18.032259, -2.631253,
                    1.145145, 6.535284, -3.654564, 0.918011, 2.922788, -7.075670, 7.536584,
                    3.307977, 19.118971, -1.368432, -7.431628, -13.131693, 1.468790, -1.465479,
                    0.383015, 1.704087, -0.298209, 1.919196, 1.837590, 0.959370, -0.431700,
                    -0.785620, 0.203429, 0.672900, 1.250775, 1.051156, -0.865649, 1.174478,
                    0.270457,
                ],
            ),
            "ramp" => (
                [6, 3, 1, 0, 2, 1, 0],
                &[
                    1.667241, -1.480724, -0.780544, -2.330126, 3.461765, -5.223094, 6.651205,
                    -0.654064, -0.895384, -0.047663, 0.162419, 2.088467, 12.462653, 2.507837,
                    -1.135575, 4.098794, -3.592888, -4.910626, -2.030992, 1.102762, -3.057842,
                    -1.513881, -11.894423, -4.318638, 3.254946, 4.910814, 8.183693, -8.178645,
                    0.550232, -3.441426, 1.657399, -1.921037, 0.192106, -3.139493, 1.331287,
                    -3.181418, 1.237995, -0.474108, 0.763335, 1.085706, -0.491852, -0.154426,
                    -1.716019,
                ],
            ),
            _ => (
                [5, 1, 11, 1, 2, 2, 1],
                &[
                    -12.029945, -1.044869, -8.868355, -4.472321, 14.125182, 14.684320, -7.015354,
                    0.239914, 1.217959, -2.118931, 0.419870, 7.407685, 5.680071, -17.454502,
                    4.292986, 11.087356, 0.138977, -3.568003, 1.218846, -18.041210, 6.818942,
                    -1.475737, 11.796192, -3.551523, -6.599466, -11.433663, -4.693353, 4.701025,
                    2.577275, -4.409765, 7.186071, 0.315869, -2.366687, -1.401652, -1.589580,
                    0.169140, 2.006725, 5.365929, -7.162812, 3.324882, 7.449601, -1.893994,
                    -11.511948,
                ],
            ),
        }
    }

    /// The fixed observations both ports run: zeros, all missing, a ramp, a wave.
    fn check_vectors() -> Vec<(&'static str, [f32; DIM])> {
        let mut ramp = [0.0f32; DIM];
        let mut wave = [0.0f32; DIM];
        for i in 0..DIM {
            ramp[i] = (i as f32) / 100.0 - 1.0;
            wave[i] = ((i as f64) * 0.37).sin() as f32 * 3.0;
        }
        vec![
            ("zeros", [0.0; DIM]),
            ("nan", [f32::NAN; DIM]),
            ("ramp", ramp),
            ("wave", wave),
        ]
    }
}
