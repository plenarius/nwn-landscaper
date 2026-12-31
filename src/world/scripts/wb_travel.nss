// SPDX-FileCopyrightText: Copyright (C) 2026 plenarius
// SPDX-License-Identifier: GPL-3.0-or-later

// World Builder: takes the player in conversation to one of the places set on whoever is speaking.
// wb_to_<n> names the waypoint, wb_gold and wb_item (an item's tag) are what it costs.
void main()
{
    object oPC = GetPCSpeaker();
    object oTo = GetWaypointByTag(GetLocalString(OBJECT_SELF, "wb_to_" + GetScriptParam("n")));
    if (!GetIsObjectValid(oPC)) return;
    if (!GetIsObjectValid(oTo)) { SendMessageToPC(oPC, "That place cannot be reached yet."); return; }

    int nGold = GetLocalInt(OBJECT_SELF, "wb_gold");
    string sItem = GetLocalString(OBJECT_SELF, "wb_item");
    object oItem = sItem == "" ? OBJECT_INVALID : GetItemPossessedBy(oPC, sItem);
    if (GetGold(oPC) < nGold || (sItem != "" && !GetIsObjectValid(oItem))) return;
    if (nGold > 0) TakeGoldFromCreature(nGold, oPC, TRUE);
    if (GetIsObjectValid(oItem))
    {
        if (GetItemStackSize(oItem) > 1) SetItemStackSize(oItem, GetItemStackSize(oItem) - 1);
        else DestroyObject(oItem);
    }
    AssignCommand(oPC, ClearAllActions());
    AssignCommand(oPC, JumpToObject(oTo));
}
