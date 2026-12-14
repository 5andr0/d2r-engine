//! Names of the original skill and missile function numbers, for the listing only (never a behaviour switch).
//!
//! PUBLIC (legacy code reconstruction): the index order of the server dispatch arrays of D2MOO
//! (github.com/ThePhrozenKeep/D2MOO, MIT, branch master read 2026-11-22): `Skills.cpp` start and do tables,
//! `MissMode.cpp` missile do, hit and damage tables. Only the index -> name pairs are kept (facts about the classic
//! game; no code). Classic game; D2R parity of the numbering is a HYPOTHESIS (the installed skills.txt / missiles.txt
//! numbers agree with the names for every skill the project has traced, e.g. 22 Nova, 28 Meteor / Blizzard,
//! missile 15 Frozen Orb). The client tables (`cltstfunc`, `cltdofunc`, `pCltDoFunc`, `pCltHitFunc`) are not in
//! that source: their names read "unknown".

const SRV_ST: &[&str] = &[
    "", "Attack_LeftHandSwing", "Kick", "Unsummon", "Arrow_Bolt", "Jab", "PowerStrike_ChargedStrike", "Impale", "Strafe", "Fend", "LightningStrike", "Inferno_ArcticBlast",
    "Telekinesis_DragonFlight", "ThunderStorm", "Hydra", "RaiseSkeleton_Mage", "PoisonDagger", "Poison_CorpseExplosion", "Attract", "BonePrison", "IronGolem", "Revive", "PsychicHammer",
    "AssasinChargeStrikes", "DragonTalon", "DragonClaw_MonFrenzy", "BladeFury", "DragonTail", "BladeShield", "Sacrifice", "", "Charge", "Conversion_Bash_Stun_Concentrate_BearSmite",
    "FindPotion_GrimWard", "FindItem", "Vengeance", "HolyShield", "Zeal_Fury_BloodLordFrenzy", "Whirlwind", "Berserk", "Leap", "LeapAttack", "FireHit", "MaggotEgg", "MaggotUp",
    "MaggotDown", "AndrialSpray", "Jump", "SwarmMove", "Nest_EvilHutSpawner", "QuickStrike", "Submerge", "Emerge", "MonInferno", "DiabRun", "Mosquito", "FeralRage_Maul", "Rabies",
    "FireClaws", "ImpInferno", "SuckBlood", "SelfResurrect", "MinionSpawner", "Corpse_VineCycler", "DragonClaw_MonFrenzy", "Throw_LeftHandThrow",
];

const SRV_DO: &[&str] = &[
    "", "Attack_LeftHandSwing", "Kick_PowerStrike_MonIceSpear_Impale_Bash_Stun_Concentrate_BearSmite_Vengeance_Berserk_FireClaws", "Throw", "Unsummon", "LeftHandThrow",
    "InnerSight_SlowMissiles", "Jab", "MultipleShot_Teeth_ShockWave", "Frenzy", "GuidedArrow_BoneSpirit", "ChargedStrike", "Strafe", "Fend_Zeal_Fury", "LightningStrike", "Dopplezon",
    "Valkyrie", "ChargedBolt_BoltSentry", "DefensiveBuff", "Inferno_ArcticBlast", "StaticField", "Telekinesis", "NovaAttack", "Blaze_EnergyShield_SpiderLay", "FireWall", "Enchant",
    "ChainLightning", "Teleport", "Meteor_Blizzard_Eruption_BaalTaunt_Catapult", "ThunderStorm", "Curse", "RaiseSkeleton_Mage", "PoisonDagger", "PsychicHammer",
    "TigerStrike_CobraStrike_RoyalStrike", "FistsOfFire_ClawsOfThunder_BladesOfIce", "ClawsOfThunder_ProgressiveFn2", "ClawsOfThunder_ProgressiveFn3",
    "FistsOfFire_BladesOfIce_ProgressiveFn2", "FistsOfFire_BladesOfIce_ProgressiveFn3", "RoyalStrike_ProgressiveFn1", "RoyalStrike_ProgressiveFn3", "DragonTalon", "ShockField",
    "BladeSentinel", "Sentry", "DragonClaw", "CloakOfShadows", "BladeFury", "ShadowWarrior_Master", "DragonTail", "MindBlast", "DragonFlight", "ApplyAreaDamage", "BladeShield",
    "CorpseExplosion", "Golem", "IronGolem", "Revive", "Attract", "BoneWall", "Confuse", "BonePrison", "PoisonExplosion", "Sacrifice", "BasicAura",
    "HolyFire_HolyShock_Sanctuary_Conviction", "Charge", "BasicShout", "FindPotion", "DoubleSwing", "Taunt", "FindItem", "BlessedHammer", "DoubleThrow", "GrimWard", "Whirlwind", "Leap",
    "LeapAttack", "Conversion", "FistOfTheHeavens", "HolyFreeze", "Redemption", "FireHit", "MaggotEgg", "UnholyBolt_ShamanFire", "MaggotDown", "MaggotLay", "AndrialSpray", "Jump",
    "SwarmMove", "Nest_EvilHutSpawner", "QuickStrike", "GargoyleTrap", "Submerge", "MonInferno", "ZakarumHeal_Bestow", "Resurrect", "MonTeleport", "PrimePoisonNova", "DiabCold",
    "FingerMageSpider", "DiabWall", "DiabRun", "DiabPrison", "DesertTurret", "ArcaneTower", "Mosquito", "RegurgitatorEat", "MonFrenzy", "Hireable_RogueMissile", "FetishAura",
    "MonCurseCast", "Scroll_Book", "Raven", "Vines", "Wearwolf_Wearbear", "Firestorm", "Twister_Tornado", "DruidSummon", "FeralRage_Maul", "Rabies", "Hunger", "Volcano",
    "Armageddon_Hurricane", "WakeOfDestruction", "ImpInferno", "SuckBlood", "CryHelp", "ImpTeleport", "VineAttack", "OverseerWhip", "ImpFireMissile", "Impregnate", "SiegeBeastStomp",
    "MinionSpawner", "DeathMaul", "FenrisRage", "CreatePerpendicularMissileLine", "BaalColdMissiles", "BaalTentacle", "BaalCorpseExplode", "ApplyAreaCombat",
    "FistsOfFire_RoyalStrike_ProgressiveFn", "Hydra", "PeriodicAreaDamage", "PeriodicRandomMissile", "UpdateRiderPath", "DoomKnightMissile", "NecromageMissile", "Smite",
    "CreateMissileAtTargetOffset", "DiabLight",
];

const MIS_SRV_DO: &[&str] = &[
    "", "BasicMissile", "PlagueJavelin_PoisonJavelin_PoisonTrap", "PoisonCloud_Blizzard_ThunderStorm_HandOfGod", "", "FireWall_ImmolationFire_MeteorFire_MoltenBoulderFirePath",
    "MoltenBoulder_FireWallMaker", "GuidedArrow_BoneSpirit", "MonBlizzCenter", "BatLightningBolt", "BlizzardCenter", "FingerMageSpider", "DiabWallMaker", "BoneWallMaker", "GrimWard",
    "FrozenOrb", "FrozenOrbNova", "CairnStones", "TowerChestSpawner", "RadamentDeath", "BladeCreeper", "Distraction", "LightningTrailingJavelin", "SuccFireBall_FirestormMaker",
    "SuccFireBall_FirestormMaker", "EruptionCenter", "Vines_PlagueVines", "Tornado", "Volcano", "RecyclerDelay", "RabiesPlague", "WakeOfDestructionMaker_BaalColdMaker", "TigerFury",
    "VineRecyclerDelay", "BaalTauntControl", "RoyalStrikeChaosIce", "BaalFxControl", "CreateTimedSubmissiles",
];

const MIS_SRV_HIT: &[&str] = &[
    "", "Fireball_ExplodingArrow_FreezingArrowExplosion", "PlagueJavelin_PoisonPotion", "ExplosivePotion_BombOnGround", "ExplodingArrow_FreezingArrow_RoyalStrikeMeteorCenter",
    "CreateRadialSubmissiles", "SpawnMonster", "HolyBolt_FistOfTheHeavenBolt", "Blaze", "ImmolationArrow", "GuidedArrow_BoneSpirit", "CreateHitSubmissiles",
    "ChainLightning_LightningStrike", "GlacialSpike_HellMeteorDown", "MeteorCenter_CatapultMeteor_RoyalStrikeMeteor", "SpiderGooLay", "SpiderGoo_VinesTrail_VinesWither", "Howl",
    "Shout_BattleCommand_BattleOrders", "FingerMageSpider", "LightningFury", "BattleCry", "FistOfTheHeavensDelay", "ExecuteSkillDo", "PantherPotOrange", "PantherPotGreen",
    "GrimWardStart", "GrimWard", "GrimWardScare", "FrozenOrb", "", "FireHead", "CairnStones", "TowerChestSpawner", "", "OrbMist", "MissileInAir", "BladeCreeper",
    "CatapultChargedBall", "ImpSpawnMonsters", "CatapultSpikeBall", "", "", "HealingVortex", "ExplodingJavelin", "LightningTrailingJavelin", "", "MoltenBoulder",
    "MoltenBoulderEmerge", "", "PlagueVinesTrail", "VolcanoDebris", "BladeFury", "RabiesContagion", "BaalSpawnMonsters", "Baalnferno", "ArmageddonControl", "BaalFxControl",
    "BaalTauntLightningControl", "BaalTauntPoisonControl",
];

const MIS_SRV_DMG: &[&str] = &[
    "", "FireArrow_MagicArrow_ColdArrow", "IceArrow_RoyalStrikeChaos", "Blaze_FireWall_ImmolationFire_MeteorFire", "IceBlast", "BlessedHammer", "MarkTargetNoTreasureClass",
    "Warcry_ShockWave", "EruptionCrack", "Twister", "BladesOfIceCubes", "RabiesContagion", "LightningJavelin", "BlessedHammerEx", "MoltenBoulder",
];

fn at(t: &[&'static str], n: i32) -> Option<&'static str> {
    usize::try_from(n).ok().and_then(|i| t.get(i)).copied().filter(|s| !s.is_empty())
}

/// Public name of function `n` of a skills.txt / missiles.txt function column; `None` = not in the public tables.
pub fn function_name(column: &str, n: i32) -> Option<String> {
    let c = column.to_ascii_lowercase();
    let (prefix, t, width) = match c.as_str() {
        "srvstfunc" => ("SKILLS_SrvSt", SRV_ST, 2),
        "srvdofunc" => ("SKILLS_SrvDo", SRV_DO, 3),
        "psrvdofunc" => ("MISSMODE_SrvDo", MIS_SRV_DO, 2),
        "psrvhitfunc" => ("MISSMODE_SrvHit", MIS_SRV_HIT, 2),
        "psrvdmgfunc" => ("MISSMODE_SrvDmg", MIS_SRV_DMG, 2),
        _ => return None,
    };
    at(t, n).map(|s| format!("{prefix}{n:0width$}_{s}"))
}
