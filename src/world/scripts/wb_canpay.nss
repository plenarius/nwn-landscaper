// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

// World Builder: TRUE when the player in conversation has the gold and the item the speaker asks for.
// The conversation says which of the speaker's variables hold them: "gold" (an amount) and "item" (an item's tag).
int StartingConditional()
{
    object oPC = GetPCSpeaker();
    string sItem = GetLocalString(OBJECT_SELF, GetScriptParam("item"));
    return GetGold(oPC) >= GetLocalInt(OBJECT_SELF, GetScriptParam("gold"))
        && (sItem == "" || GetIsObjectValid(GetItemPossessedBy(oPC, sItem)));
}
