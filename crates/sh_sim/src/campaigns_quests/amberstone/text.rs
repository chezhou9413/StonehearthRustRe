use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{ClanDispatch, GameWorld, JobId, Request};

type Page = (&'static str, String, &'static [&'static str]);

//整天的委托用天表示，含随机归期的委托保留小时范围。
fn duration(hours: f32) -> String {
    if hours % 24.0 == 0.0 { lang::message("sim.campaigns_quests.days", &[format_args!("{}", hours / 24.0)]) } else { lang::message("sim.campaigns_quests.hours_2", &[format_args!("{hours}")]) }
}

impl ClanDispatch {
    //选人和邀请显示相同的职业等级及不限职业的名额。
    pub(super) fn crew_text(self, world: &GameWorld, owner: u8) -> String {
        let mut roles = Vec::new();
        let mut free = 0;
        for seat in &self.definition(world, owner).seats {
            let Some(alias) = &seat.job else { free += 1; continue; };
            let job = JobId::by_alias(&world.resources, alias).expect_text("sim.campaigns_quests.job_assignments_verified");
            let label = world.job_display_name(owner, job);
            roles.push(if seat.job_level == 0 { lang::message("sim.campaigns_quests.one", &[format_args!("{label}")]) }
                else { lang::message("sim.campaigns_quests.level_higher", &[format_args!("{}", seat.job_level), format_args!("{label}")]) });
        }
        if free > 0 {
            roles.push(if roles.is_empty() && free == 1 { "i18n(sim.campaigns_quests.one_hearthling)".into() }
                else if roles.is_empty() { lang::message("sim.campaigns_quests.hearthlings", &[format_args!("{free}")]) } else { lang::message("sim.campaigns_quests.more_hearthlings", &[format_args!("{free}")]) });
        }
        roles.join(lang::tr("ui.common.list_separator"))
    }

    //随机时长在确认外派后才抽取。
    pub(super) fn time_text(self, world: &GameWorld, owner: u8) -> String {
        let [base, extra] = self.definition(world, owner).hours;
        if extra > 0.0 { lang::message("sim.campaigns_quests.hours", &[format_args!("{base}"), format_args!("{}", base + extra)]) } else { duration(base) }
    }

    //委托展示基础奖励，实际经验仍受职业等级上限和智慧日影响。
    pub(super) fn return_reward(self, world: &GameWorld, owner: u8) -> String {
        let task = self.definition(world, owner);
        let visit = &world.resources.vanilla.as_ref().expect_text("sim.campaigns_quests.visiting_schools_need_clan_definition").amberstone.visit;
        let mut result = lang::message("sim.campaigns_quests.visiting_continuing", &[format_args!("{}", duration(visit.hours))]);
        if task.xp > 0 {
            let who = if task.seats.len() > 1 { "i18n(sim.campaigns_quests.each)" } else { "" };
            result.push_str(&lang::message("sim.campaigns_quests.available_little_professional_experience", &[format_args!("{who}"), format_args!("{}", task.xp)]));
        }
        result
    }
}

//中文对白按节点和选项编号排列，转场及奖励由战役文件决定。
pub(super) fn page(name: &str, node: &str, world: &GameWorld, owner: u8) -> Page {
    let title = match name {
        "00_sighting_intro" | "00_sighting_intro_rc_na" => "i18n(sim.campaigns_quests.visitor_night)",
        "00_sighting_outro" | "00b_sighting_outro" => "i18n(sim.campaigns_quests.footprints_dawn)",
        "01_strange_trading_intro" | "01_strange_trading_outro_a" | "01_strange_trading_outro_b" => "i18n(sim.campaigns_quests.mysterious_trade)",
        "02a_hello_friend_intro" => "i18n(sim.campaigns_quests.friend_beneath_hood)",
        "11_shook_down_intro" => "i18n(sim.campaigns_quests.trouble_cave)",
        "14_chase_scene_intro" | "14_chase_scene_abandon" => "i18n(sim.campaigns_quests.fugitive_rabbit)",
        "23_borrow_crafter_outro" => "i18n(sim.campaigns_quests.amber_stonesman_back)",
        "15_crystal_charging_intro" => "i18n(sim.campaigns_quests.filling_crystals)",
        "20_partnership_intro" => "i18n(sim.campaigns_quests.amberstone_alliance)",
        "21_residents_intro" | "21_residents_outro_a" => "i18n(sim.campaigns_quests.s_home)",
        "30_geomancy_intro" => "i18n(sim.campaigns_quests.inheritance_earth_s_arts)",
        "40_recipe_sharing_intro" | "40_recipe_sharing_outro" => "i18n(sim.campaigns_quests.sharing_clan_crafts)",
        "50_titan_dialog" => "i18n(sim.campaigns_quests.shadow_ground)",
        "56_display_titan_arbalest_instructions" => "i18n(sim.campaigns_quests.before_storm)",
        "51_slayer_charging_message" => "i18n(sim.campaigns_quests.crossbows_gaining_power)",
        "52_slayer_ready_dialog" | "52_slayer_ready_again_dialog" => "i18n(sim.campaigns_quests.arbalest_ready)",
        "53_slayer_fired_dialog" => "i18n(sim.campaigns_quests.titanic_crossbow)",
        "57_titan_defeated_dialog" | "59_titan_already_killed_dialog" => "i18n(sim.campaigns_quests.s_raining_through_sky)",
        "58_prompt_for_recurring_bun_citizen" => "i18n(sim.campaigns_quests.new_neighbors_afar)",
        _ if name.starts_with("12_") => "i18n(sim.campaigns_quests.seeds_family_flowers)",
        _ => "i18n(sim.campaigns_quests.seconded_trades_crafts)",
    };
    let (body, replies): (&str, &[&str]) = match (name, node) {
        ("00_sighting_intro", _) => ("i18n(sim.campaigns_quests.sounds_little_weird_i_swear)",
            &["i18n(sim.campaigns_quests.try_five_baskets_carrots)", "i18n(sim.campaigns_quests.re_probably_looking)"]),
        ("00_sighting_intro_rc_na", _) => ("i18n(sim.campaigns_quests.i_saw_two_giant_rabbit)",
            &["i18n(sim.campaigns_quests.let_s_try_five_baskets)", "i18n(sim.campaigns_quests.i_think_s_trick)"]),
        ("00_sighting_outro" | "00b_sighting_outro", _) => ("i18n(sim.campaigns_quests.basket_taken_away_s_bunch)", &["i18n(sim.campaigns_quests.put_note_away)"]),
        ("01_strange_trading_intro", "msg1") => ("i18n(sim.campaigns_quests.little_guy_hood_came_up)",
            &["i18n(sim.campaigns_quests.okay_i_ll_get_ready)", "i18n(sim.campaigns_quests.sorry_we_cant_spare_food)"]),
        ("01_strange_trading_intro", _) => ("i18n(sim.campaigns_quests.may_fields_grow_rich_every)", &["i18n(sim.campaigns_quests.s_weird)"]),
        ("01_strange_trading_outro_a", _) => ("i18n(sim.campaigns_quests.traveller_ran_out_town_basket)", &["i18n(sim.campaigns_quests.take_gift)"]),
        ("01_strange_trading_outro_b", _) => ("i18n(sim.campaigns_quests.travelers_picked_up_basket_mysteriously)", &["i18n(sim.campaigns_quests.take_gift)"]),
        ("02a_hello_friend_intro", "msg0") => ("i18n(sim.campaigns_quests.shadows_under_hood_hesitated_moment)", &["……"]),
        ("02a_hello_friend_intro", "msg1") => ("i18n(sim.campaigns_quests.two_long_eared_ears_pop)",
            &["i18n(sim.campaigns_quests.s)", "i18n(sim.campaigns_quests.s_why_i_love_vegetables)"]),
        ("02a_hello_friend_intro", "msg2") => ("i18n(sim.campaigns_quests.i_m_sasha_amber_stones)",
            &["i18n(sim.campaigns_quests.talk_rabbit_man)", "i18n(sim.campaigns_quests.welcome_sasha)"]),
        ("02a_hello_friend_intro", _) => ("i18n(sim.campaigns_quests.these_four_lights_heart_my)",
            &["i18n(sim.campaigns_quests.thank_2)", "i18n(sim.campaigns_quests.wait_what_darkness)"]),
        ("11_shook_down_intro", "msg1") => ("i18n(sim.campaigns_quests.goblin_touched_entrance_cave_we)",
            &["i18n(sim.campaigns_quests.let_s_make_wooden_door)", "i18n(sim.campaigns_quests.let_s_do)", "i18n(sim.campaigns_quests.i_t_help_now)"]),
        ("11_shook_down_intro", "msg2_a") => ("i18n(sim.campaigns_quests.please_let_me_know_when)", &["i18n(sim.campaigns_quests.ok_2)"]),
        ("11_shook_down_intro", "msg2_b") => ("i18n(sim.campaigns_quests.have_potion_wounded_get_through)", &["i18n(sim.campaigns_quests.leave_us)"]),
        ("11_shook_down_intro", _) => ("i18n(sim.campaigns_quests.take_care_yourself_every_hole)", &["i18n(sim.campaigns_quests.peace_upon)"]),
        ("12_heirbloom_intro", "msg1") => ("i18n(sim.campaigns_quests.we_haven_t_had_family)",
            &["i18n(sim.campaigns_quests.farmers_will_love)", "i18n(sim.campaigns_quests.next_time)"]),
        ("12_heirbloom_intro", _) => ("i18n(sim.campaigns_quests.i_ll_give_philosophies_now)", &["i18n(sim.campaigns_quests.thank)"]),
        ("12_heirbloom_return", "msg1") => ("i18n(sim.campaigns_quests.how_family_flowers_we_want)", &["i18n(sim.campaigns_quests.i_ll_get_ready)", "i18n(sim.campaigns_quests.wait_green_part)"]),
        ("12_heirbloom_return", _) => ("i18n(sim.campaigns_quests.course_will_eat_red_stuff)", &["i18n(sim.campaigns_quests.i_see)"]),
        ("12_heirbloom_return_repeated", "msg1") => ("i18n(sim.campaigns_quests.family_thinking_about_family_s)", &["i18n(sim.campaigns_quests.yes)", "i18n(sim.campaigns_quests.time_2)"]),
        ("12_heirbloom_return_repeated", _) => ("i18n(sim.campaigns_quests.then_i_ll_come_back)", &["i18n(sim.campaigns_quests.have_good_trip)"]),
        ("12_heirbloom_outro", _) => ("i18n(sim.campaigns_quests.s_long_overdue_smell_thank)", &["i18n(sim.campaigns_quests.i_ll_see_later)"]),
        ("14_chase_scene_intro", "msg1") => ("i18n(sim.campaigns_quests.wounded_rabbit_came_limping_help)",
            &["i18n(sim.campaigns_quests.stay_we_ll_block_chase)", "i18n(sim.campaigns_quests.let_s_wrap_up)", "i18n(sim.campaigns_quests.sorry_we_cant_help)"]),
        ("14_chase_scene_intro", "msg2") => ("i18n(sim.campaigns_quests.give_me_two_vials_mini)", &["i18n(sim.campaigns_quests.i_ll_look)"]),
        ("14_chase_scene_intro" | "14_chase_scene_abandon", _) => ("i18n(sim.campaigns_quests.s_while_since_i_ve)", &["i18n(sim.campaigns_quests.good_luck)"]),
        ("15_crystal_charging_intro", "msg1") => ("i18n(sim.campaigns_quests.we_ve_living_underground_years)", &["i18n(sim.campaigns_quests.what_we_do)"]),
        ("15_crystal_charging_intro", "msg2") => ("i18n(sim.campaigns_quests.put_capacitating_base_ground_when)", &["i18n(sim.campaigns_quests.leave_us)", "i18n(sim.campaigns_quests.time)"]),
        ("15_crystal_charging_intro", "msg3") => ("i18n(sim.campaigns_quests.i_ll_put_base_seat)", &["i18n(sim.campaigns_quests.take_base_seat)"]),
        ("15_crystal_charging_intro", _) => ("i18n(sim.campaigns_quests.i_see_maybe_next_time)", &["i18n(sim.campaigns_quests.bye)"]),
        ("20_partnership_intro", "msg1") => ("i18n(sim.campaigns_quests.sasha_s_behind_pebble_cargo)",
            &["i18n(sim.campaigns_quests.nice_meet)", "i18n(sim.campaigns_quests.s_pleasure)", "i18n(sim.campaigns_quests.we_re_happy_too)"]),
        ("20_partnership_intro", _) => ("i18n(sim.campaigns_quests.accordance_rules_caves_we_form)", &["i18n(sim.campaigns_quests.s_honor_join)", "i18n(sim.campaigns_quests.wait_minute_stoneworm)"]),
        ("21_residents_intro", "msg1") => ("i18n(sim.campaigns_quests.two_risk_loving_people_want)", &["i18n(sim.campaigns_quests.course)", "i18n(sim.campaigns_quests.s_room)"]),
        ("21_residents_intro", "msg2_a") => ("i18n(sim.campaigns_quests.great_when_they_leave_cave)", &["i18n(sim.campaigns_quests.what_s_plan)"]),
        ("21_residents_intro", "msg2_b") => ("i18n(sim.campaigns_quests.set_up_base_set_up)", &["i18n(sim.campaigns_quests.take_base_seat)"]),
        ("21_residents_intro", _) => ("i18n(sim.campaigns_quests.well_they_ll_little_disappointed)", &["i18n(sim.campaigns_quests.good_bye)"]),
        ("21_residents_outro_a", _) => ("i18n(sim.campaigns_quests.s_lovely_home_two_new)", &["i18n(sim.campaigns_quests.welcome_house)"]),
        _ if name.starts_with("borrow_intro_") || name == "23_borrow_crafter_outro" => {
            let Request::Borrow(job) = world.towns[owner as usize].story.amberstone_progress.request else { unreachable!() };
            let mission = ClanDispatch::Borrow(job);
            if name == "23_borrow_crafter_outro" {
                return (title, lang::message("sim.campaigns_quests.partner_returned_clan_s_reputation", &[format_args!("{}", mission.return_reward(world, owner))]), &["i18n(sim.campaigns_quests.welcome_back)"]);
            }
            return (title, lang::message("sim.campaigns_quests.clan_needs_help_about_after", &[format_args!("{}", mission.crew_text(world, owner)),
                format_args!("{}", mission.time_text(world, owner))]), &["i18n(sim.campaigns_quests.choose_resident)", "i18n(sim.campaigns_quests.s_enough_men)"]);
        }
        ("30_geomancy_intro", "offer") => return (title, lang::message("sim.campaigns_quests.i_d_like_send_one", &[format_args!("{}", ClanDispatch::Study.crew_text(world, owner)),
            format_args!("{}", ClanDispatch::Study.time_text(world, owner))]), &["i18n(sim.campaigns_quests.okay)", "i18n(sim.campaigns_quests.i_don_t_think_so)"]),
        ("30_geomancy_intro", "accept") => return (title, lang::message("sim.campaigns_quests.take_time_apprenticeships_will_leave", &[format_args!("{}", ClanDispatch::Study.time_text(world, owner))]), &["i18n(sim.campaigns_quests.selection_apprentices)"]),
        ("40_recipe_sharing_intro", "msg1") => return (title, lang::message("sim.campaigns_quests.i_ve_seen_craftsmen_work", &[format_args!("{}", ClanDispatch::Recipes.crew_text(world, owner))]), &["i18n(sim.campaigns_quests.good_idea)", "i18n(sim.campaigns_quests.i_don_t_have)"]),
        ("40_recipe_sharing_intro", "accept") => return (title, lang::message("sim.campaigns_quests.one_hand_one_hand_then", &[format_args!("{}", ClanDispatch::Recipes.time_text(world, owner))]), &["i18n(sim.campaigns_quests.select_trades_crafts)"]),
        ("40_recipe_sharing_outro", _) => return (title, lang::message("sim.campaigns_quests.craftsmen_returned_safely_they_ve", &[format_args!("{}", ClanDispatch::Recipes.return_reward(world, owner)),
            format_args!("{}", world.clan_recipes(owner).len())]), &["i18n(sim.campaigns_quests.take_recipe)"]),
        ("50_titan_dialog", "favor2") => return (title, lang::message("sim.campaigns_quests.please_lend_us_after_we", &[format_args!("{}", ClanDispatch::Workshop.crew_text(world, owner)),
            format_args!("{}", ClanDispatch::Workshop.time_text(world, owner))]), &["i18n(sim.campaigns_quests.we_re_willing_help)", "i18n(sim.campaigns_quests.i_t_get_my_hands)", "i18n(sim.campaigns_quests.we_didn_t_mean_go)"]),
        ("50_titan_dialog", "accept") => return (title, lang::message("sim.campaigns_quests.thank_please_pick_out_assignment", &[format_args!("{}", ClanDispatch::Workshop.slots(world, owner))]), &["i18n(sim.campaigns_quests.ok_2)"]),
        _ => history(name, node),
    };
    (title, body.into(), replies)
}

//地术、工艺和泰坦邀请都允许在最终答复前反悔。
fn history(name: &str, node: &str) -> (&'static str, &'static [&'static str]) {
    match (name, node) {
        ("30_geomancy_intro", "msg1") => ("i18n(sim.campaigns_quests.elders_have_decided_teach_valuable)",
            &["i18n(sim.campaigns_quests.yeah_let_s_get_down)", "i18n(sim.campaigns_quests.let_s_talk_about_history)"]),
        ("30_geomancy_intro", "story1") => ("i18n(sim.campaigns_quests.all_things_rise_fall_sky)", &["i18n(sim.campaigns_quests.then_why_still_here)"]),
        ("30_geomancy_intro", "story2") => ("i18n(sim.campaigns_quests.we_found_earth_spreading_magic)", &["i18n(sim.campaigns_quests.did_all_rabbits_do)"]),
        ("30_geomancy_intro", "story3a") => ("i18n(sim.campaigns_quests.orcs_refuse_learn_earth_they)", &["i18n(sim.campaigns_quests.then)"]),
        ("30_geomancy_intro", "story3b") => ("i18n(sim.campaigns_quests.city_consumes_magic_faster_than)", &["i18n(sim.campaigns_quests.sounds_little_dreary)"]),
        ("30_geomancy_intro", "story4") => ("i18n(sim.campaigns_quests.yeah_friend_save_rest_next)", &["i18n(sim.campaigns_quests.tell_me_about_earth)"]),
        ("30_geomancy_intro", "reject") => ("i18n(sim.campaigns_quests.could_only_chance_learn_do)", &["i18n(sim.campaigns_quests.confirm_waiver)", "i18n(sim.campaigns_quests.wait_we_re_willing_go)"]),
        ("30_geomancy_intro", _) => ("i18n(sim.campaigns_quests.then_leave_rabbit_s_secret)", &["i18n(sim.campaigns_quests.good_bye)"]),
        ("40_recipe_sharing_intro", "reject") => ("i18n(sim.campaigns_quests.i_won_t_invite_again)", &["i18n(sim.campaigns_quests.confirm_waiver)", "i18n(sim.campaigns_quests.wait_let_s_go)"]),
        ("40_recipe_sharing_intro", _) => ("i18n(sim.campaigns_quests.looks_like_i_need_know)", &["i18n(sim.campaigns_quests.thank_coming)"]),
        ("50_titan_dialog", "greet") => ("i18n(sim.campaigns_quests.friends_we_have_something_important)", &["i18n(sim.campaigns_quests.please_tell_us)", "i18n(sim.campaigns_quests.what_i_do)"]),
        ("50_titan_dialog", "story1") => ("i18n(sim.campaigns_quests.remember_rabbit_s_era_when)", &["i18n(sim.campaigns_quests.yes_please_continue)"]),
        ("50_titan_dialog", "story2") => ("i18n(sim.campaigns_quests.era_snakes_over_era_monkeys)", &["i18n(sim.campaigns_quests.what_kind_consequences)"]),
        ("50_titan_dialog", "story3") => ("i18n(sim.campaigns_quests.phoenix_built_ancient_city_rabbits)", &["i18n(sim.campaigns_quests.doesn_t_sound_good)"]),
        ("50_titan_dialog", "story4") => ("i18n(sim.campaigns_quests.crisis_finally_passed_evil_forces)", &["i18n(sim.campaigns_quests.where_s_power)"]),
        ("50_titan_dialog", "story5") => ("i18n(sim.campaigns_quests.humans_flee_coast_north_remaining)", &["i18n(sim.campaigns_quests.i_see_2)"]),
        ("50_titan_dialog", "favor1") => ("i18n(sim.campaigns_quests.s_waking_titan_below_town)", &["i18n(sim.campaigns_quests.what_do_we_have_do)"]),
        ("50_titan_dialog", "delay") => ("i18n(sim.campaigns_quests.let_s_do_ourselves_we)", &["i18n(sim.campaigns_quests.i_ll_see_then)", "i18n(sim.campaigns_quests.wait_let_s_talk_about)"]),
        ("50_titan_dialog", _) => ("i18n(sim.campaigns_quests.i_understand_we_ll_still)", &["i18n(sim.campaigns_quests.goodbye_sasha)", "i18n(sim.campaigns_quests.wait_let_s_talk_about)"]),
        ("56_display_titan_arbalest_instructions", "msg1") => ("i18n(sim.campaigns_quests.crossbows_ready_when_re_ready)", &["i18n(sim.campaigns_quests.how_do_use_crossbows)"]),
        ("56_display_titan_arbalest_instructions", _) => ("i18n(sim.campaigns_quests.please_leave_here_beginning_storm)", &["i18n(sim.campaigns_quests.i_remember)"]),
        ("51_slayer_charging_message", _) => ("i18n(sim.campaigns_quests.crystal_extracting_energy_storm_until)", &["i18n(sim.campaigns_quests.i_see)"]),
        ("52_slayer_ready_dialog", _) => ("i18n(sim.campaigns_quests.crystals_full_selecting_crossbows_opening)", &["i18n(sim.campaigns_quests.prepare_launch)"]),
        ("52_slayer_ready_again_dialog", _) => ("i18n(sim.campaigns_quests.once_again_crossbow_full_s)", &["i18n(sim.campaigns_quests.ok_2)"]),
        ("53_slayer_fired_dialog", _) => ("i18n(sim.campaigns_quests.blow_took_percent_titan_s)", &["i18n(sim.campaigns_quests.keep_town_secure)"]),
        ("57_titan_defeated_dialog", "greet") => ("i18n(sim.campaigns_quests.rain_stopped_sasha_stood_sun)", &["i18n(sim.campaigns_quests.welcome_back)"]),
        ("57_titan_defeated_dialog", "intro") => ("i18n(sim.campaigns_quests.children_s_laughs_heard_again)", &["i18n(sim.campaigns_quests.i_m_glad_everyone_s)"]),
        ("57_titan_defeated_dialog", "request1") => ("i18n(sim.campaigns_quests.we_have_geologist_who_wants)", &["i18n(sim.campaigns_quests.tell_me_about)"]),
        ("57_titan_defeated_dialog", "request2") => ("i18n(sim.campaigns_quests.get_fifth_class_geologist_stay)", &["i18n(sim.campaigns_quests.course)", "i18n(sim.campaigns_quests.thank_him_us)"]),
        ("57_titan_defeated_dialog", "accept1") => ("i18n(sim.campaigns_quests.he_will_set_out_seed)", &["i18n(sim.campaigns_quests.too)"]),
        ("57_titan_defeated_dialog", "reject1") => ("i18n(sim.campaigns_quests.sure_won_t_invite_him)", &["i18n(sim.campaigns_quests.ok)", "i18n(sim.campaigns_quests.wait_i_ll_think_about)"]),
        ("57_titan_defeated_dialog", _) => ("i18n(sim.campaigns_quests.sasha_s_long_breath_clan)",
            &["i18n(sim.campaigns_quests.i_m_glad_re_back)", "i18n(sim.campaigns_quests.s_honor_help)", "i18n(sim.campaigns_quests.friends)"]),
        ("58_prompt_for_recurring_bun_citizen", _) => ("i18n(sim.campaigns_quests.s_rabbit_worker_monument_would)", &["i18n(sim.campaigns_quests.welcome_aboard)", "i18n(sim.campaigns_quests.time)"]),
        ("59_titan_already_killed_dialog", "greet") => ("i18n(sim.campaigns_quests.i_came_ask_help_peace)", &["i18n(sim.campaigns_quests.titan_s_down)"]),
        ("59_titan_already_killed_dialog", "intro") => ("i18n(sim.campaigns_quests.so_did_do_know_how)", &["i18n(sim.campaigns_quests.tell_us)"]),
        ("59_titan_already_killed_dialog", "story1") => ("i18n(sim.campaigns_quests.ancient_catastrophe_leaves_darkness_beneath)", &["i18n(sim.campaigns_quests.s_safe_now)"]),
        ("59_titan_already_killed_dialog", _) => ("i18n(sim.campaigns_quests.yes_may_children_both_communities)", &["i18n(sim.campaigns_quests.have_good_trip)"]),
        _ => unreachable!(),
    }
}
