use super::look_cost::{Control, prepare};
use super::*;

const CONTROLS: [Control; 4] = [
    (
        "two",
        "二費のロイヤルパラディン",
        "フォロワー",
        2,
        &["ロイヤルパラディン"],
    ),
    (
        "three",
        "三費のロイヤルパラディン",
        "フォロワー",
        3,
        &["ロイヤルパラディン"],
    ),
    ("other", "別の仲間", "フォロワー", 1, &[]),
    (
        "spell",
        "ロイヤルパラディンの魔法",
        "スペル",
        2,
        &["ロイヤルパラディン"],
    ),
];

fn prepared() -> &'static SelectedEffects {
    static READY: OnceLock<SelectedEffects> = OnceLock::new();
    READY.get_or_init(|| prepare(&CONTROLS, "3"))
}

#[test]
fn cp03_032_puts_a_low_original_cost_royal_paladin_follower_into_play() {
    look_cost_cp02::check_fanfare("CP03-032", "look-cp03", prepared(), &CONTROLS);
}
