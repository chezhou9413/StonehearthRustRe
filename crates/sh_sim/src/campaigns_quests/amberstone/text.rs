use super::{ClanDispatch, GameWorld, JobId, Request};

type Page = (&'static str, String, &'static [&'static str]);

//整天的委托用天表示，含随机归期的委托保留小时范围。
fn duration(hours: f32) -> String {
    if hours % 24.0 == 0.0 { format!("{} 天", hours / 24.0) } else { format!("{hours} 小时") }
}

impl ClanDispatch {
    //选人和邀请显示相同的职业等级及不限职业的名额。
    pub(super) fn crew_text(self, world: &GameWorld, owner: u8) -> String {
        let mut roles = Vec::new();
        let mut free = 0;
        for seat in &self.definition(world, owner).seats {
            let Some(alias) = &seat.job else { free += 1; continue; };
            let job = JobId::by_alias(&world.resources, alias).expect("派遣职业已核对");
            let label = world.job_display_name(owner, job);
            roles.push(if seat.job_level == 0 { format!("一名{label}") }
                else { format!("一名至少 {} 级的{label}", seat.job_level) });
        }
        if free > 0 {
            roles.push(if roles.is_empty() && free == 1 { "一名居民".into() }
                else if roles.is_empty() { format!("{free} 名居民") } else { format!("另 {free} 名居民") });
        }
        roles.join("、")
    }

    //随机时长在确认外派后才抽取。
    pub(super) fn time_text(self, world: &GameWorld, owner: u8) -> String {
        let [base, extra] = self.definition(world, owner).hours;
        if extra > 0.0 { format!("{base} 至 {} 小时", base + extra) } else { duration(base) }
    }

    //委托展示基础奖励，实际经验仍受职业等级上限和智慧日影响。
    pub(super) fn return_reward(self, world: &GameWorld, owner: u8) -> String {
        let task = self.definition(world, owner);
        let visit = &world.resources.vanilla.as_ref().expect("访学需要氏族定义").amberstone.visit;
        let mut result = format!("访学加成持续 {}", duration(visit.hours));
        if task.xp > 0 {
            let who = if task.seats.len() > 1 { "每人" } else { "" };
            result.push_str(&format!("，{who}可获 {} 点职业经验", task.xp));
        }
        result
    }
}

//中文对白按节点和选项编号排列，转场及奖励由战役文件决定。
pub(super) fn page(name: &str, node: &str, world: &GameWorld, owner: u8) -> Page {
    let title = match name {
        "00_sighting_intro" | "00_sighting_intro_rc_na" => "夜里的访客",
        "00_sighting_outro" | "00b_sighting_outro" => "清晨的脚印",
        "01_strange_trading_intro" | "01_strange_trading_outro_a" | "01_strange_trading_outro_b" => "神秘的交易",
        "02a_hello_friend_intro" => "兜帽下的朋友",
        "11_shook_down_intro" => "地洞里的麻烦",
        "14_chase_scene_intro" | "14_chase_scene_abandon" => "逃亡的兔人",
        "23_borrow_crafter_outro" => "琥珀石工匠归来",
        "15_crystal_charging_intro" => "为水晶充能",
        "20_partnership_intro" => "琥珀石的盟约",
        "21_residents_intro" | "21_residents_outro_a" => "安家之所",
        "30_geomancy_intro" => "地术的传承",
        "40_recipe_sharing_intro" | "40_recipe_sharing_outro" => "分享氏族工艺",
        "50_titan_dialog" => "地下的阴影",
        "56_display_titan_arbalest_instructions" => "风暴之前",
        "51_slayer_charging_message" => "巨弩正在蓄能",
        "52_slayer_ready_dialog" | "52_slayer_ready_again_dialog" => "巨弩就绪",
        "53_slayer_fired_dialog" => "巨弩命中泰坦",
        "57_titan_defeated_dialog" | "59_titan_already_killed_dialog" => "雨过天晴",
        "58_prompt_for_recurring_bun_citizen" => "远道而来的新邻居",
        _ if name.starts_with("12_") => "传家花的种子",
        _ => "借调工匠",
    };
    let (body, replies): (&str, &[&str]) = match (name, node) {
        ("00_sighting_intro", _) => ("听起来有点离奇，可我发誓，昨夜在镇子边看见了一对大得出奇的兔耳朵！",
            &["放五篮胡萝卜试试", "你大概看花眼了"]),
        ("00_sighting_intro_rc_na", _) => ("我昨夜看见草丛里竖着两只巨大的兔耳朵。再走近一步，它们就不见了。",
            &["留下五篮蔬菜试试", "大概是看花眼了"]),
        ("00_sighting_outro" | "00b_sighting_outro", _) => ("菜篮被人取走了。地上印着一串小脚印，还留了一张道谢的字条。氏族声望增加 2 点。", &["收好字条"]),
        ("01_strange_trading_intro", "msg1") => ("一个披着兜帽的小个子走上前来。听说这里的蔬菜格外鲜美，能匀出五篮吗？我有东西可以交换。",
            &["好，我去准备", "抱歉，余粮不多"]),
        ("01_strange_trading_intro", _) => ("愿你们的田地年年丰收。旅者裹紧斗篷，消失在小径的尽头。", &["真奇怪……"]),
        ("01_strange_trading_outro_a", _) => ("旅者抱着菜篮向城外跑去。离开前，他答应在附近种下一片浆果丛。", &["收下回礼"]),
        ("01_strange_trading_outro_b", _) => ("旅者接过菜篮，神秘地指了指城外。过一会儿，去看看那片糖铃花吧！", &["收下回礼"]),
        ("02a_hello_friend_intro", "msg0") => ("兜帽下的身影犹豫片刻，终于伸手掀开了帽子。", &["……"]),
        ("02a_hello_friend_intro", "msg1") => ("两只长耳朵弹了出来。来客甩了甩耳朵，向你郑重地行了一礼。",
            &["果然是你！", "难怪这么爱吃蔬菜"]),
        ("02a_hello_friend_intro", "msg2") => ("我是琥珀石氏族的萨沙·轻足。多谢你们的好意，族人们很喜欢你们种的菜。",
            &["会说话的……兔人？", "欢迎你，萨沙"]),
        ("02a_hello_friend_intro", _) => ("这四盏石灯是我族的心意。愿它们在黑暗中为你们照亮归途。",
            &["谢谢你！", "等等，什么黑暗？"]),
        ("11_shook_down_intro", "msg1") => ("哥布林摸到了地洞的入口！我们需要十扇木门封住通道，也需要八瓶小型治疗药水救治伤员。",
            &["我们来做木门", "我们来配药", "暂时帮不上忙"]),
        ("11_shook_down_intro", "msg2_a") => ("等十扇木门做好了，请立即通知我。", &["好"]),
        ("11_shook_down_intro", "msg2_b") => ("有了药水，伤员们就能撑过这一关。请备好八瓶小型治疗药水。", &["交给我们"]),
        ("11_shook_down_intro", _) => ("每座地洞都要先照顾好自己。我懂的。", &["祝你们平安"]),
        ("12_heirbloom_intro", "msg1") => ("我们很久没有吃过传家花了。能请你们的农夫试着种一些吗？",
            &["农夫们一定乐意", "下次吧"]),
        ("12_heirbloom_intro", _) => ("我把种法教给你们。现在就能在农田里选择传家花，等它长好了我再来。", &["多谢指教"]),
        ("12_heirbloom_return", "msg1") => ("传家花长得好吗？我们想要十捆绿色的茎叶。", &["我去准备", "等等，绿色的部分？"]),
        ("12_heirbloom_return", _) => ("当然！难道你们会吃下面那些红红的东西？我们只要纤维。", &["明白了"]),
        ("12_heirbloom_return_repeated", "msg1") => ("族里又惦记起传家花了。还有十捆纤维可以交换吗？", &["有的", "这回没有了"]),
        ("12_heirbloom_return_repeated", _) => ("那我改天再来。愿你们有个好收成！", &["一路顺风"]),
        ("12_heirbloom_outro", _) => ("真是久违的味道。谢谢你们替我们找回它！氏族声望增加 1 点。", &["回头见"]),
        ("14_chase_scene_intro", "msg1") => ("受伤的兔人一瘸一拐地跑来。救命！两个狗头人带着狼在追我，我实在跑不动了。",
            &["留下来，我们挡住追兵", "我们帮你包扎", "抱歉，帮不上忙"]),
        ("14_chase_scene_intro", "msg2") => ("给我两瓶小型治疗药水、两卷轻型绷带，我就能撑到家了。", &["我去找找"]),
        ("14_chase_scene_intro" | "14_chase_scene_abandon", _) => ("已经好一阵没听到狼嚎了。也许还有机会甩掉它们。", &["祝你好运"]),
        ("15_crystal_charging_intro", "msg1") => ("我们长年住在地下，那里没有阳光，氏族的水晶快要耗尽能量了。", &["我们能做什么？"]),
        ("15_crystal_charging_intro", "msg2") => ("把充能基座安放在地面，等它蓄满能量。夜里要当心，亮光可能引来狼群。", &["交给我们", "这次不行"]),
        ("15_crystal_charging_intro", "msg3") => ("我会把基座放在旗帜旁。安放后每小时充入 2 点能量，充到 70 点我就来取走。", &["收下基座"]),
        ("15_crystal_charging_intro", _) => ("我明白了，也许下次吧。", &["再见"]),
        ("20_partnership_intro", "msg1") => ("萨沙身后跟着一只驮着货的石虫。朋友们，能结识你们是琥珀石氏族的荣幸！",
            &["幸会……", "荣幸之至！", "我们也很高兴"]),
        ("20_partnership_intro", _) => ("依照地洞间的习俗，我们以雕像结盟。这只小石虫也留下来帮你们搬运物资。", &["很荣幸能与你们结盟", "等等，石虫？"]),
        ("21_residents_intro", "msg1") => ("两位爱冒险的族人想来地面生活。你们愿意接纳他们吗？", &["当然欢迎", "暂时没地方了"]),
        ("21_residents_intro", "msg2_a") => ("太好了！他们离开地洞以后，需要靠一座琥珀石基座维持与大地的联系。", &["该怎么布置？"]),
        ("21_residents_intro", "msg2_b") => ("放好这座基座，在十格以内布置两张床，让基座处的魅力达到 3。你能在城镇战役页查看进度。", &["收下基座"]),
        ("21_residents_intro", _) => ("好吧，他们会有点失望。不过还有下次机会。", &["再会"]),
        ("21_residents_outro_a", _) => ("好温馨的家！两位新邻居已经迫不及待要搬进来了。", &["欢迎他们入住"]),
        _ if name.starts_with("borrow_intro_") || name == "23_borrow_crafter_outro" => {
            let Request::Borrow(job) = world.towns[owner as usize].story.amberstone_progress.request else { unreachable!() };
            let mission = ClanDispatch::Borrow(job);
            if name == "23_borrow_crafter_outro" {
                return (title, format!("你们的伙伴已经回来了！{}。氏族声望增加 1 点。", mission.return_reward(world, owner)), &["欢迎回来！"]);
            }
            return (title, format!("氏族需要{}帮忙。大约 {} 后，我们就会送人回来。",
                mission.crew_text(world, owner), mission.time_text(world, owner)), &["选择一名居民", "人手不够"]);
        }
        ("30_geomancy_intro", "offer") => return (title, format!("愿意派{}来地洞学地术吗？入门要花 {}。长老们也许很快就会改变主意。",
            ClanDispatch::Study.crew_text(world, owner), ClanDispatch::Study.time_text(world, owner)), &["好啊！", "还是算了"]),
        ("30_geomancy_intro", "accept") => return (title, format!("慢慢挑选吧。学徒将离开城镇 {}，回来时就是一名地术师了。",
            ClanDispatch::Study.time_text(world, owner)), &["挑选学徒"]),
        ("40_recipe_sharing_intro", "msg1") => return (title, format!("我看过你们的工匠干活了。要不要派{}来学学氏族的手艺？",
            ClanDispatch::Recipes.crew_text(world, owner)), &["好主意", "不必了"]),
        ("40_recipe_sharing_intro", "accept") => return (title, format!("一人一门手艺。{} 后他们就能带着新配方回来。",
            ClanDispatch::Recipes.time_text(world, owner)), &["选择工匠"]),
        ("40_recipe_sharing_outro", _) => return (title, format!("工匠们平安归来。{}。他们带回了 {} 项新工艺。",
            ClanDispatch::Recipes.return_reward(world, owner), world.clan_recipes(owner).len()), &["收下配方"]),
        ("50_titan_dialog", "favor2") => return (title, format!("请借给我们{}。{} 后，我们会把巨弩送到这里。接下来的围攻可能很漫长。",
            ClanDispatch::Workshop.crew_text(world, owner), ClanDispatch::Workshop.time_text(world, owner)), &["我们愿意帮忙", "暂时抽不出人手", "我们无意开战"]),
        ("50_titan_dialog", "accept") => return (title, format!("谢谢你们。请在派遣委托里选好 {} 名居民，一起出发。",
            ClanDispatch::Workshop.slots(world, owner)), &["好"]),
        _ => history(name, node),
    };
    (title, body.into(), replies)
}

//地术、工艺和泰坦邀请都允许在最终答复前反悔。
fn history(name: &str, node: &str) -> (&'static str, &'static [&'static str]) {
    match (name, node) {
        ("30_geomancy_intro", "msg1") => ("长老们决定传授你们一项珍贵的技艺。你们了解地术与琥珀石氏族的渊源吗？",
            &["听过了，说正事吧", "请讲讲这段历史"]),
        ("30_geomancy_intro", "story1") => ("世间万物随天上的轮回兴衰。如今是猴的纪元，受眷顾的是人类。再往前是蛇和兽人，更早以前才轮到我们。", &["那你们怎么还在？"]),
        ("30_geomancy_intro", "story2") => ("我们发现大地也在散发魔力。地术师通过琥珀石调和这些力量，让我们在纪元结束后仍能保持原来的模样。", &["所有兔人都做到了吗？"]),
        ("30_geomancy_intro", "story3a") => ("兽人拒绝学习地术。他们说这违背轮回，地底的魔力太过危险。其实他们并没有说错。", &["后来呢？"]),
        ("30_geomancy_intro", "story3b") => ("大城消耗魔力的速度超过了大地恢复的速度。我们只好退到地下，分散居住，耐心等候。", &["听上去有些沉闷"]),
        ("30_geomancy_intro", "story4") => ("是啊，朋友。剩下的故事留到下次讲吧。", &["说说地术吧"]),
        ("30_geomancy_intro", "reject") => ("这可能是唯一的学习机会。你真的决定放弃吗？", &["确定放弃", "等等，我们愿意去"]),
        ("30_geomancy_intro", _) => ("那就让兔人的秘法留在地洞里吧。我们仍是朋友，后会有期。", &["再会"]),
        ("40_recipe_sharing_intro", "reject") => ("我可不会再邀请第二次了。你们确定吗？", &["确定放弃", "等等，我们去"]),
        ("40_recipe_sharing_intro", _) => ("看来我还得多了解一下人类的审美。", &["谢谢你特意跑一趟"]),
        ("50_titan_dialog", "greet") => ("朋友们，我们有一件要紧事相求。要先听听这片土地的往事吗？", &["请告诉我们", "先说要帮什么忙"]),
        ("50_titan_dialog", "story1") => ("记得兔人的纪元吗？我们退居地下的时候，把许多城市和遗迹留在了地面上。", &["记得，请继续"]),
        ("50_titan_dialog", "story2") => ("蛇的纪元结束，猴的纪元开始。人类的聪慧带来了空前繁荣，也带来了意想不到的后果。", &["什么后果？"]),
        ("50_titan_dialog", "story3") => ("凤凰城建在一座古老的兔人城市上。人类发掘了废墟里的力量，却唤醒了无法驾驭的东西。", &["听起来不妙"]),
        ("50_titan_dialog", "story4") => ("危机最终过去了，可散落各处的邪恶力量并未消失。", &["那些力量去了哪里？"]),
        ("50_titan_dialog", "story5") => ("人类逃向海岸和北方。残余的黑暗却沉入地底，吸取大地的魔力，逐渐凝成你们所说的泰坦。", &["原来如此"]),
        ("50_titan_dialog", "favor1") => ("镇子下方就有一只正在苏醒的泰坦。我们想在它长成之前消灭它，保护两族的后代。", &["需要我们做什么？"]),
        ("50_titan_dialog", "delay") => ("那就由我们自己完工吧。大约八到十天后，我们会再来。", &["到时再见", "等等，再商量一下"]),
        ("50_titan_dialog", _) => ("我理解。我们仍会把它造好。十八到二十天后我再带它回来，希望你们能改变心意。", &["再会，萨沙", "等等，再商量一下"]),
        ("56_display_titan_arbalest_instructions", "msg1") => ("巨弩已经架好了。准备好应付一场漫长的风暴以后，就可以从城镇战役页召唤泰坦。", &["巨弩要怎样使用？"]),
        ("56_display_titan_arbalest_instructions", _) => ("请将它留在原地。风暴开始时它会有一半能量。收起或搬迁它会暂停蓄能。", &["我记住了"]),
        ("51_slayer_charging_message", _) => ("水晶正在汲取风暴的能量。在它蓄满之前，保护好镇上的居民。", &["明白了"]),
        ("52_slayer_ready_dialog", _) => ("水晶已经蓄满了！选中巨弩，或打开城镇战役页，点击“发射琥珀石巨弩”就能重创泰坦。", &["准备发射"]),
        ("52_slayer_ready_again_dialog", _) => ("巨弩再一次蓄满了。时机到了！", &["好"]),
        ("53_slayer_fired_dialog", _) => ("刚才那一击削去了泰坦两成生命。巨弩已经开始重新蓄能，可以再次使用。", &["继续守住城镇"]),
        ("57_titan_defeated_dialog", "greet") => ("雨停了。萨沙站在阳光里，久久望着你们的城镇。", &["欢迎回来！"]),
        ("57_titan_defeated_dialog", "intro") => ("地洞里又能听见孩子们的笑声了。朋友们，谢谢你们。", &["很高兴大家都平安"]),
        ("57_titan_defeated_dialog", "request1") => ("我们有一位地术师，想亲眼看看这片重获新生的土地。", &["说来听听"]),
        ("57_titan_defeated_dialog", "request2") => ("能让这位五级地术师在镇上住下来吗？我们也会送来地术材料。", &["当然欢迎", "代我们谢过他吧"]),
        ("57_titan_defeated_dialog", "accept1") => ("他会带着地芽、大地精华和建材出发。愿你们在这里安居。", &["你们也是"]),
        ("57_titan_defeated_dialog", "reject1") => ("确定不邀请他来吗？错过这次机会就没有下一次了。", &["确定", "等等，我再考虑一下"]),
        ("57_titan_defeated_dialog", _) => ("萨沙长舒一口气。无论今后轮回如何变迁，氏族都会记住这份情谊。",
            &["总算还上这份人情了", "能帮上忙是我们的荣幸", "为了朋友"]),
        ("58_prompt_for_recurring_bun_citizen", _) => ("纪念碑旁来了一位兔人工人。你们愿意让这位远道而来的新邻居定居吗？", &["欢迎加入", "这次不行"]),
        ("59_titan_already_killed_dialog", "greet") => ("我原本是来请求援助的，可大地已经恢复了平静。", &["泰坦已经倒下了"]),
        ("59_titan_already_killed_dialog", "intro") => ("原来是你们做到了！你们知道自己拯救了多少座地洞吗？", &["告诉我们吧"]),
        ("59_titan_already_killed_dialog", "story1") => ("古老的灾难把黑暗留在地底。它靠着琥珀石所需的魔力生长，一点点逼近我们的家园。", &["现在安全了"]),
        ("59_titan_already_killed_dialog", _) => ("是的。愿两族的孩子都能平安长大。谢谢你们，地面上的朋友。", &["一路顺风"]),
        _ => unreachable!(),
    }
}
