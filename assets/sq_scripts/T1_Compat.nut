// Clean-room 64-bit Squirrel compatibility scripts for original Thief: The Dark Project (1998).
// Loaded automatically by Thief1Remastered.exe without shadowing mods/thiefee.kpf/sq_scripts/init.nut.

print("[T1Compat] loaded\n");

function T1TweqControl(oid, tweqType, doOp)
{
    if (!Object.Exists(oid))
        return;
    try {
        local r = ActReact.GetReactionNamed("tweq_control");
        if (r != 0)
        {
            ActReact.React(r, 1.0, oid, 0, tweqType, doOp);
            return;
        }
    } catch (e) {}

    // Direct property fallback for common Model / Joint tweqs
    if (tweqType == eTweqType.kTweqTypeModels && Property.Possessed(oid, "StTweqModels"))
    {
        if (doOp == eTweqDo.kTweqDoActivate || doOp == eTweqDo.kTweqDoForward)
            Property.Set(oid, "StTweqModels", "AnimS", 1);
        else if (doOp == eTweqDo.kTweqDoReverse)
            Property.Set(oid, "StTweqModels", "AnimS", 3);
        else if (doOp == eTweqDo.kTweqDoHalt)
            Property.Set(oid, "StTweqModels", "AnimS", 0);
    }
    else if (tweqType == eTweqType.kTweqTypeJoints && Property.Possessed(oid, "StTweqJoints"))
    {
        local v = (doOp == eTweqDo.kTweqDoHalt) ? 0 : ((doOp == eTweqDo.kTweqDoReverse) ? 3 : 1);
        Property.Set(oid, "StTweqJoints", "Joint1AnimS", v);
    }
}

// Re-implements TFix's TransformLock from script-t1.osm for Miss 7 (Watchman's Grave coin switch)
class TransformLock extends SqRootScript
{
    function OnNowUnlocked()
    {
        T1TweqControl(self, eTweqType.kTweqTypeModels, eTweqDo.kTweqDoActivate);
        T1TweqControl(self, eTweqType.kTweqTypeJoints, eTweqDo.kTweqDoActivate);
        Property.Set(self, "KeyDst", "RegionMask", 0);
        Sound.PlayEnvSchema(self, "Event Acquire", self, 0, 0);
    }
}
