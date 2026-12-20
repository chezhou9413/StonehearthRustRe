pub mod common;

use sh_assets::vanilla::recipes::work::{Action, Tool, effect_uri};

//按配方的短名读取覆盖链和父效果，核对男女动作、工坊道具及踩果粒子。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_work_effects() {
    let db = common::ace_assets().unwrap();
    for name in ["work_wait", "chisel_2", "chop_block", "work_cook_dough", "brewer_stirring",
        "treading_red", "treading_apple", "treading_violet", "treading_date", "treading_pear",
        "treading_plum", "treading_purple"] {
        let uri = effect_uri(name);
        let action = Action::load(&db, &uri).unwrap().unwrap();
        assert!(action.male.duration_sec() > 0.0, "{name}");
        assert!(action.female.as_ref().unwrap().duration_sec() > 0.0, "{name}");
        for item in &action.attachments {
            if let Tool::Item(model) = &item.tool {
                db.load_qb(model.standard.as_ref().unwrap()).unwrap();
            }
        }
        if name.starts_with("treading_") {
            assert_eq!(action.attachments[0].bone, "carry");
            let doc = db.registry.load_merged_json(&db.vfs, &uri).unwrap();
            let bubbles = doc["tracks"]["must_bubbles"]["cubemitter"].as_str().unwrap();
            db.load_cubemitter(bubbles).unwrap();
        }
        if matches!(name, "work_cook_dough" | "chisel_2") {
            assert_eq!(action.attachments.len(), 2, "{name}");
        }
    }
    let direct = "/stonehearth_ace/data/rigs/entities/humans/effects/brewer_stirring.json";
    let brewer = Action::load(&db, &effect_uri(direct)).unwrap().unwrap();
    assert!(matches!(brewer.attachments[0].tool, Tool::MainHand));
}
