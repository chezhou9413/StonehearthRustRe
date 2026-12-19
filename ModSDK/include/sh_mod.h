#pragma once
#include <stdint.h>
#include <stddef.h>

//所有字符串都是 UTF-8 字节段，不带终止符。指针只在当前回调中有效。
typedef struct ShText { const uint8_t* ptr; size_t len; } ShText;
typedef struct ShCall ShCall;
typedef int64_t (*ShService)(void*, uint32_t, ShText, ShText, int64_t);
typedef size_t (*ShRead)(void*, ShText, uint8_t*, size_t);
typedef int32_t (*ShHandler)(ShCall*);

struct ShCall {
    uint32_t phase, flags, owner, actor;
    uint64_t tick;
    float pos[3];
    uint32_t level;
    double input, result, args[4], params[4];
    ShText subject, id;
    void* context;
    ShService service;
    ShRead read;
};

#define SH_CONTINUE (0)
#define SH_SKIP (1)
#define SH_ERROR (-1)
#define SH_PREFIX (1)
#define SH_POSTFIX (2)
#define SH_EVENT (3)
#define SH_SKIPPED (1)
#define SH_STRENGTH (2)
#define SH_LOADED (4)
#define SH_LOG (1)
#define SH_LOG_INFO (0)
#define SH_LOG_WARN (1)
#define SH_LOG_ERROR (2)
#define SH_LOG_DEBUG (3)
#define SH_NOTIFY (2)
#define SH_GET (3)
#define SH_SET (4)
#define SH_DROP (5)
#define SH_QUERY (6)
#define SH_SEASON (7)
#define SH_CITIZEN (8)
#define SH_CAMP (9)
#define SH_GONG (10)
#define SH_PATCH_DEF (11)
#define SH_AFTER (12)
#define SH_BULLETIN (13)
#define SH_PUT_TEXT (14)
#define SH_API_LEVEL (1)
#define SH_SELECT (15)
#define SH_FIELD (16)
#define SH_SELECT_NTH (17)
#define SH_TAKE (18)
#define SH_CHANGE_GOLD (19)
#define SH_AWARD_XP (20)
#define SH_START_WORK (21)
#define SH_CANCEL_WORK (22)
#define SH_CAN_WORK (23)
#define SH_CANCEL_TIMER (24)
#define SH_ENQUEUE_CRAFT (25)
#define SH_UNLOCK_RECIPE (26)
#define SH_TOWN_BULLETIN (27)
#define SH_WORK_STATUS (28)
#define SH_WORK_PRODUCT (29)
#define SH_WORK_READY (1)
#define SH_WORK_UNAVAILABLE (2)
#define SH_WORK_ROLE (3)
#define SH_WORK_NO_STATION (4)
#define SH_WORK_BUSY (5)
#define SH_WORK_BLOCKED (6)
#define SH_WORK_MISSING_INPUT (7)
#define SH_WORK_MANUAL (8)
#define SH_WORK_DISABLED (9)
#define SH_WORK_OFF_SHIFT (10)
#define SH_WORK_COOLDOWN (11)
#define SH_WORK_LIMIT (12)
#define SH_WORK_SATISFIED (13)
#define SH_WORK_CONDITION (14)
#define SH_COMP_HAS (30)
#define SH_COMP_ATTACH (31)
#define SH_COMP_REMOVE (32)
#define SH_COMP_GET (33)
#define SH_COMP_SET (34)
#define SH_COMP_ADD (35)
#define SH_COMP_TEXT (36)
#define SH_ENTITY_CITIZEN (1)
#define SH_ENTITY_BUILDING (2)
#define SH_ENTITY_FURNITURE (3)
#define SH_ENTITY_OBJECT (4)
#define SH_COMP_ATTACHED (1)
#define SH_COMP_UPDATED (2)
#define SH_COMP_REMOVED (3)
#define SH_AUTO_STATUS (37)
#define SH_AUTO_PRIORITY (38)
#define SH_AUTO_WAIT (39)
#define SH_CAST_SKILL (40)
#define SH_SKILL_STATUS (41)
#define SH_SKILL_WAIT (42)
#define SH_STATUS_APPLY (43)
#define SH_STATUS_REMOVE (44)
#define SH_STATUS_STACKS (45)
#define SH_STATUS_WAIT (46)
#define SH_WORK_GOTO (47)
#define SH_WORK_MOVE (48)
#define SH_WORK_ABORT (49)
#define SH_COMBAT_FOCUS (50)
#define SH_ENTITY_HOSTILE (5)
#define SH_STATUS_GAINED (1)
#define SH_STATUS_REFRESHED (2)
#define SH_STATUS_CLEARED (3)
#define SH_STATUS_EXPIRED (4)
#define SH_HIT_MELEE (1)
#define SH_HIT_PROJECTILE (2)
#define SH_HIT_SKILL (3)
#define SH_HIT_PERIODIC (4)
#define SH_HIT_OTHER (5)
#define SH_SKILL_READY (1)
#define SH_SKILL_UNAVAILABLE (2)
#define SH_SKILL_ROLE (3)
#define SH_SKILL_COOLDOWN (4)
#define SH_SKILL_TARGET (5)
#define SH_SKILL_RANGE (6)
#define SH_SKILL_BLOCKED (7)
#define SH_SKILL_SILENCED (8)
#define SH_SKILL_RECOVERY (9)
#define SH_INVALID (INT64_MIN)
#define SH_UI_LABEL (100)
#define SH_UI_HEADING (101)
#define SH_UI_BUTTON (102)
#define SH_UI_CHECKBOX (103)
#define SH_UI_SLIDER (104)
#define SH_UI_INPUT (105)
#define SH_UI_PROGRESS (106)
#define SH_UI_SEPARATOR (107)
#define SH_UI_IMAGE (108)
#define SH_UI_ACTION (109)
#define SH_UI_SPACE (110)
#define SH_UI_COLOR (111)
#define SH_UI_SECTION (112)
#define SH_UI_OPEN (113)
#define SH_UI_ICON_BUTTON (114)
#define SH_UI_CAN_ACTION (115)
#define SH_UI_TOOLTIP (116)
#define SH_UI_COMBO (117)
#define SH_UI_RESET (118)
#define SH_UI_REMOTE (8)

//使用 Windows x64 默认布局和 C 调用约定。未识别的处理器必须返回空指针。
#ifdef __cplusplus
static_assert(sizeof(ShCall) == 176, "ShCall ABI v1");
extern "C" {
#else
_Static_assert(sizeof(ShCall) == 176, "ShCall ABI v1");
#endif
__declspec(dllexport) ShHandler sh_mod_bind_v1(uint32_t size, ShText name);
#ifdef __cplusplus
}
#endif
