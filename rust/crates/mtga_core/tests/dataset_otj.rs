//! Port of `tests/test_dataset.py` against the OTJ snapshot in `tests/data`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use mtga_core::dataset::{ArchetypeStat, Dataset};
use mtga_core::utils::FileIntegrity;

fn snapshot() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/data/OTJ_PremierDraft_Data_2024_5_3.json")
}

/// Shared read-only dataset; tests that call `&mut self` getters clone nothing
/// but build their own through [`fresh`].
fn fresh() -> Dataset {
    let mut dataset = Dataset::detached(false, None);
    assert_eq!(
        dataset.open_file(&snapshot()).unwrap(),
        FileIntegrity::Valid
    );
    dataset
}

fn shared() -> &'static Dataset {
    static DATASET: OnceLock<Dataset> = OnceLock::new();
    DATASET.get_or_init(fresh)
}

const NAMES: &[&str] = &[
    "Another Round",
    "Archangel of Tithes",
    "Armored Armadillo",
    "Aven Interrupter",
    "Bounding Felidar",
    "Bovine Intervention",
    "Bridled Bighorn",
    "Claim Jumper",
    "Dust Animus",
    "Eriette's Lullaby",
    "Final Showdown",
    "Fortune, Loyal Steed",
    "Frontier Seeker",
    "Getaway Glamer",
    "High Noon",
    "Holy Cow",
    "Inventive Wingsmith",
    "Lassoed by the Law",
    "Mystical Tether",
    "Nurturing Pixie",
    "Omenport Vigilante",
    "One Last Job",
    "Outlaw Medic",
    "Prairie Dog",
    "Prosperity Tycoon",
    "Requisition Raid",
    "Rustler Rampage",
    "Shepherd of the Clouds",
    "Sheriff of Safe Passage",
    "Stagecoach Security",
    "Steer Clear",
    "Sterling Keykeeper",
    "Sterling Supplier",
    "Take Up the Shield",
    "Thunder Lasso",
    "Trained Arynx",
    "Vengeful Townsfolk",
    "Wanted Griffin",
    "Archmage's Newt",
    "Canyon Crab",
    "Daring Thunder-Thief",
    "Deepmuck Desperado",
    "Djinn of Fool's Fall",
    "Double Down",
    "Duelist of the Mind",
    "Emergent Haunting",
    "Failed Fording",
    "Fblthp, Lost on the Range",
    "Fleeting Reflection",
    "Geralf, the Fleshwright",
    "Geyser Drake",
    "Harrier Strix",
    "Jailbreak Scheme",
    "The Key to the Vault",
    "Loan Shark",
    "Marauding Sphinx",
    "Metamorphic Blast",
    "Nimble Brigand",
    "Outlaw Stitcher",
    "Peerless Ropemaster",
    "Phantom Interference",
    "Plan the Heist",
    "Razzle-Dazzler",
    "Seize the Secrets",
    "Shackle Slinger",
    "Shifting Grift",
    "Slickshot Lockpicker",
    "Slickshot Vault-Buster",
    "Spring Splasher",
    "Step Between Worlds",
    "Stoic Sphinx",
    "Stop Cold",
    "Take the Fall",
    "This Town Ain't Big Enough",
    "Three Steps Ahead",
    "Visage Bandit",
    "Ambush Gigapede",
    "Binding Negotiation",
    "Blacksnag Buzzard",
    "Blood Hustler",
    "Boneyard Desecrator",
    "Caustic Bronco",
    "Consuming Ashes",
    "Corrupted Conviction",
    "Desert's Due",
    "Desperate Bloodseeker",
    "Fake Your Own Death",
    "Forsaken Miner",
    "Gisa, the Hellraiser",
    "Hollow Marauder",
    "Insatiable Avarice",
    "Kaervek, the Punisher",
    "Lively Dirge",
    "Mourner's Surprise",
    "Neutralize the Guards",
    "Nezumi Linkbreaker",
    "Overzealous Muscle",
    "Pitiless Carnage",
    "Rakish Crew",
    "Rattleback Apothecary",
    "Raven of Fell Omens",
    "Rictus Robber",
    "Rooftop Assassin",
    "Rush of Dread",
    "Servant of the Stinger",
    "Shoot the Sheriff",
    "Skulduggery",
    "Tinybones Joins Up",
    "Tinybones, the Pickpocket",
    "Treasure Dredger",
    "Unfortunate Accident",
    "Unscrupulous Contractor",
    "Vadmir, New Blood",
    "Vault Plunderer",
    "Brimstone Roundup",
    "Calamity, Galloping Inferno",
    "Caught in the Crossfire",
    "Cunning Coyote",
    "Deadeye Duelist",
    "Demonic Ruckus",
    "Discerning Peddler",
    "Explosive Derailment",
    "Ferocification",
    "Gila Courser",
    "Great Train Heist",
    "Hell to Pay",
    "Hellspur Brute",
    "Hellspur Posse Boss",
    "Highway Robbery",
    "Irascible Wolverine",
    "Iron-Fist Pulverizer",
    "Longhorn Sharpshooter",
    "Magda, the Hoardmaster",
    "Magebane Lizard",
    "Mine Raider",
    "Outlaws' Fury",
    "Prickly Pair",
    "Quick Draw",
    "Quilled Charger",
    "Reckless Lackey",
    "Resilient Roadrunner",
    "Return the Favor",
    "Rodeo Pyromancers",
    "Scalestorm Summoner",
    "Scorching Shot",
    "Slickshot Show-Off",
    "Stingerback Terror",
    "Take for a Ride",
    "Terror of the Peaks",
    "Thunder Salvo",
    "Trick Shot",
    "Aloe Alchemist",
    "Ankle Biter",
    "Beastbond Outcaster",
    "Betrayal at the Vault",
    "Bristlepack Sentry",
    "Bristly Bill, Spine Sower",
    "Cactarantula",
    "Colossal Rattlewurm",
    "Dance of the Tumbleweeds",
    "Drover Grizzly",
    "Freestrider Commando",
    "Freestrider Lookout",
    "Full Steam Ahead",
    "Giant Beaver",
    "Gold Rush",
    "Goldvein Hydra",
    "Hardbristle Bandit",
    "Intrepid Stablemaster",
    "Map the Frontier",
    "Ornery Tumblewagg",
    "Outcaster Greenblade",
    "Outcaster Trailblazer",
    "Patient Naturalist",
    "Railway Brawler",
    "Rambling Possum",
    "Raucous Entertainer",
    "Reach for the Sky",
    "Rise of the Varmints",
    "Smuggler's Surprise",
    "Snakeskin Veil",
    "Spinewoods Armadillo",
    "Spinewoods Paladin",
    "Stubborn Burrowfiend",
    "Throw from the Saddle",
    "Trash the Town",
    "Tumbleweed Rising",
    "Voracious Varmint",
    "Akul the Unrepentant",
    "Annie Flash, the Veteran",
    "Annie Joins Up",
    "Assimilation Aegis",
    "At Knifepoint",
    "Badlands Revival",
    "Baron Bertram Graywater",
    "Bonny Pall, Clearcutter",
    "Breeches, the Blastmaker",
    "Bruse Tarl, Roving Rancher",
    "Cactusfolk Sureshot",
    "Congregation Gryff",
    "Doc Aurlock, Grizzled Genius",
    "Eriette, the Beguiler",
    "Ertha Jo, Frontier Mentor",
    "Form a Posse",
    "Ghired, Mirror of the Wilds",
    "The Gitrog, Ravenous Ride",
    "Honest Rutstein",
    "Intimidation Campaign",
    "Jem Lightfoote, Sky Explorer",
    "Jolene, Plundering Pugilist",
    "Kambal, Profiteering Mayor",
    "Kellan Joins Up",
    "Kellan, the Kid",
    "Kraum, Violent Cacophony",
    "Laughing Jasper Flint",
    "Lazav, Familiar Stranger",
    "Lilah, Undefeated Slickshot",
    "Make Your Own Luck",
    "Malcolm, the Eyes",
    "Marchesa, Dealer of Death",
    "Miriam, Herd Whisperer",
    "Obeka, Splitter of Seconds",
    "Oko, the Ringleader",
    "Pillage the Bog",
    "Rakdos Joins Up",
    "Rakdos, the Muscle",
    "Riku of Many Paths",
    "Roxanne, Starfall Savant",
    "Ruthless Lawbringer",
    "Satoru, the Infiltrator",
    "Selvala, Eager Trailblazer",
    "Seraphic Steed",
    "Slick Sequence",
    "Taii Wakeen, Perfect Shot",
    "Vial Smasher, Gleeful Grenadier",
    "Vraska Joins Up",
    "Vraska, the Silencer",
    "Wrangler of the Damned",
    "Wylie Duke, Atiin Hero",
    "Bandit's Haul",
    "Boom Box",
    "Gold Pan",
    "Lavaspur Boots",
    "Luxurious Locomotive",
    "Mobile Homestead",
    "Oasis Gardener",
    "Redrock Sentinel",
    "Silver Deputy",
    "Sterling Hound",
    "Tomb Trawler",
    "Abraded Bluffs",
    "Arid Archway",
    "Bristling Backwoods",
    "Conduit Pylons",
    "Creosote Heath",
    "Eroded Canyon",
    "Festering Gulch",
    "Forlorn Flats",
    "Jagged Barrens",
    "Lonely Arroyo",
    "Lush Oasis",
    "Mirage Mesa",
    "Sandstorm Verge",
    "Soured Springs",
    "Jace Reawakened",
    "Bucolic Ranch",
    "Blooming Marsh",
    "Botanical Sanctum",
    "Concealed Courtyard",
    "Inspiring Vantage",
    "Spirebluff Canal",
    "Stoneforge Mystic",
    "Brazen Borrower",
    "Desertion",
    "Morbid Opportunist",
    "Port Razer",
    "Scapeshift",
    "Mystic Snake",
    "Notion Thief",
    "Desert",
    "Prismatic Vista",
    "Collector's Cage",
    "Grand Abolisher",
    "Oltec Matterweaver",
    "Rest in Peace",
    "Esoteric Duplicator",
    "Simulacrum Synthesizer",
    "Worldwalker Helm",
    "Greed's Gambit",
    "Harvester of Misery",
    "Hostile Investigator",
    "Generous Plunderer",
    "Legion Extruder",
    "Memory Vessel",
    "Molten Duplication",
    "Territory Forge",
    "Ancient Cornucopia",
    "Bristlebud Farmer",
    "Omenpath Journey",
    "Sandstorm Salvager",
    "Vaultborn Tyrant",
    "Loot, the Key to Everything",
    "Pest Control",
    "Lost Jitte",
    "Lotus Ring",
    "Nexus of Becoming",
    "Sword of Wealth and Power",
    "Torpor Orb",
    "Transmutation Font",
    "Fomori Vault",
    "Tarnation Vista",
    "Fell the Mighty",
    "Fierce Retribution",
    "Journey to Nowhere",
    "Leyline Binding",
    "Pariah",
    "Path to Exile",
    "Archive Trap",
    "Archmage's Charm",
    "Commandeer",
    "Essence Capture",
    "Mana Drain",
    "Mindbreak Trap",
    "Repulse",
    "Heartless Pillage",
    "Imp's Mischief",
    "Murder",
    "Overwhelming Forces",
    "Reanimate",
    "Surgical Extraction",
    "Thoughtseize",
    "Collective Defiance",
    "Crackle with Power",
    "Electrodominance",
    "Fling",
    "Indomitable Creativity",
    "Skewer the Critics",
    "Skullcrack",
    "Clear Shot",
    "Force of Vigor",
    "Pest Infestation",
    "Primal Command",
    "Primal Might",
    "Thornado",
    "Abrupt Decay",
    "Anguished Unmaking",
    "Back for More",
    "Bedevil",
    "Buried in the Garden",
    "Crime /// Punishment",
    "Cruel Ultimatum",
    "Decimate",
    "Decisive Denial",
    "Detention Sphere",
    "Endless Detour",
    "Fractured Identity",
    "Hindering Light",
    "Humiliate",
    "Hypothesizzle",
    "Ionize",
    "Oko, Thief of Crowns",
    "Outlaws' Merriment",
    "Ride Down",
    "Savage Smash",
    "Siphon Insight",
    "Terminal Agony",
    "Tyrant's Scorn",
    "Vanishing Verse",
    "Villainous Wealth",
    "Void Rend",
    "Voidslime",
    "Contagion Engine",
    "Grindstone",
    "Mindslaver",
    "Unlicensed Hearse",
    "Dust Bowl",
];

/// `test_otj_get_ids_by_name`
#[test]
fn otj_get_ids_by_name() {
    let ds = shared();
    let four = [
        "Rest in Peace",
        "Thoughtseize",
        "Djinn of Fool's Fall",
        "Slick Sequence",
    ];
    assert_eq!(
        ds.get_ids_by_name(&four),
        ["87050", "90718", "90389", "90579"]
    );
    assert_eq!(
        ds.get_ids_by_name_as_int(&four).unwrap(),
        [87050, 90718, 90389, 90579]
    );
    let mixed = [
        "Brazen Borrower",
        "Fake Card",
        "Mentor of the Meek",
        "Crime /// Punishment",
    ];
    assert_eq!(ds.get_ids_by_name(&mixed), ["90652", "90737"]);
    assert_eq!(ds.get_ids_by_name_as_int(&mixed).unwrap(), [90652, 90737]);
    let none = ["Consign /// Oblivion", "Shock", "Enlisted Wurm"];
    assert!(ds.get_ids_by_name(&none).is_empty());
    assert!(ds.get_ids_by_name_as_int(&none).unwrap().is_empty());
    let empty: [&str; 0] = [];
    assert!(ds.get_ids_by_name(&empty).is_empty());
    assert!(ds.get_ids_by_name_as_int(&empty).unwrap().is_empty());
}

/// `test_otj_get_names_by_id`
#[test]
fn otj_get_names_by_id() {
    let mut ds = fresh();
    let four = [
        "Rest in Peace",
        "Thoughtseize",
        "Djinn of Fool's Fall",
        "Slick Sequence",
    ];
    assert_eq!(
        ds.get_names_by_id(&["73807", "73905", "90389", "90579"]),
        four
    );
    assert_eq!(ds.get_names_by_id(&[73807, 73905, 90389, 90579]), four);
    assert_eq!(
        ds.get_names_by_id(&[70186, 90737]),
        ["Brazen Borrower", "Crime /// Punishment"]
    );
    assert_eq!(
        ds.get_names_by_id(&["73807", "73905", "ABCD", "90579"]),
        ["Rest in Peace", "Thoughtseize", "Slick Sequence"]
    );
    assert_eq!(
        ds.get_names_by_id(&["73807", "73905", "", "90579"]),
        ["Rest in Peace", "Thoughtseize", "Slick Sequence"]
    );
    assert!(ds.get_names_by_id::<&str>(&[]).is_empty());
}

/// `test_otj_get_data_by_id`
#[test]
fn otj_get_data_by_id() {
    let mut ds = fresh();
    type Expected<'a> = Vec<(&'a str, f64, &'a str)>;
    let cases: [(Vec<i64>, Expected); 3] = [
        (vec![73807], vec![("Rest in Peace", 2.0, "{1}{W}")]),
        (vec![90389], vec![("Djinn of Fool's Fall", 5.0, "{4}{U}")]),
        (
            vec![73905, 90389],
            vec![
                ("Thoughtseize", 1.0, "{B}"),
                ("Djinn of Fool's Fall", 5.0, "{4}{U}"),
            ],
        ),
    ];
    for (ids, expected) in cases {
        let got = ds.get_data_by_id(&ids);
        assert_eq!(got.len(), expected.len());
        for (card, (name, cmc, cost)) in got.iter().zip(expected) {
            assert_eq!(
                (card.name_or_empty(), card.cmc, card.mana_cost.as_str()),
                (name, cmc, cost)
            );
        }
    }
    assert_eq!(
        ds.get_data_by_id(&["73807"])[0].name_or_empty(),
        "Rest in Peace"
    );
    assert!(ds.get_data_by_id::<i64>(&[]).is_empty());
}

/// `test_otj_get_data_by_name`
#[test]
fn otj_get_data_by_name() {
    let ds = shared();
    let got = ds.get_data_by_name(&["Thoughtseize", "Djinn of Fool's Fall"]);
    assert_eq!(got.len(), 2);
    assert_eq!(
        (
            got[0].name_or_empty(),
            got[0].cmc,
            got[0].mana_cost.as_str()
        ),
        ("Thoughtseize", 1.0, "{B}")
    );
    assert_eq!(got[1].mana_cost, "{4}{U}");
    assert_eq!(ds.get_data_by_name(&["Rest in Peace"])[0].cmc, 2.0);
    assert!(ds.get_data_by_name(&["Nope"]).is_empty());
    let empty: [&str; 0] = [];
    assert!(ds.get_data_by_name(&empty).is_empty());
}

/// `test_open_file_fail`
#[test]
fn open_file_fail() {
    let mut ds = Dataset::detached(false, None);
    assert_eq!(
        ds.open_file(Path::new("fake_location")).unwrap(),
        FileIntegrity::ErrorMissingFile
    );
}

/// `test_get_all_names`
#[test]
fn get_all_names() {
    let got = shared().get_all_names();
    let mut got_sorted = got.clone();
    got_sorted.sort();
    got_sorted.dedup();
    assert_eq!(got.len(), got_sorted.len(), "names are distinct");
    let mut expected: Vec<&str> = NAMES.to_vec();
    expected.sort();
    expected.dedup();
    assert_eq!(got_sorted, expected);
}

/// `test_get_card_archetypes_by_field_fail_invalid_name`
#[test]
fn archetypes_invalid_name() {
    assert!(
        shared()
            .get_card_archetypes_by_field("FakeCard", "gihwr")
            .is_empty()
    );
}

/// `test_get_card_archetypes_by_field_fail_invalid_field`
#[test]
fn archetypes_invalid_field() {
    assert!(
        shared()
            .get_card_archetypes_by_field("Hardbristle Bandit", "fakefield")
            .is_empty()
    );
}

/// `test_get_card_archetypes_by_field_fail_empty`
#[test]
fn archetypes_empty_when_no_data() {
    assert!(
        shared()
            .get_card_archetypes_by_field("Rest in Peace", "gihwr")
            .is_empty()
    );
}

/// `test_get_card_archetypes_by_field_pass`
#[test]
fn archetypes_pass() {
    let expected = [
        ("", "All Decks", 55.88, 76984.0),
        ("Selesnya", "WG", 55.73, 18851.0),
        ("Golgari", "BG", 57.23, 17442.0),
        ("Gruul", "RG", 54.26, 10838.0),
        ("Simic", "UG", 55.59, 8925.0),
        ("Sultai", "UBG", 58.9, 4175.0),
        ("Naya", "WRG", 55.73, 3734.0),
        ("Abzan", "WBG", 54.6, 3590.0),
        ("Bant", "WUG", 53.63, 2657.0),
        ("Jund", "BRG", 54.84, 2336.0),
        ("Temur", "URG", 55.69, 1968.0),
        ("Green", "G", 60.09, 917.0),
    ];
    let got = shared().get_card_archetypes_by_field("Hardbristle Bandit", "gihwr");
    let want: Vec<ArchetypeStat> = expected
        .iter()
        .map(|(name, colors, value, sample_count)| ArchetypeStat {
            name: name.to_string(),
            colors: colors.to_string(),
            value: *value,
            sample_count: *sample_count,
        })
        .collect();
    assert_eq!(got, want);
}

/// `OTJ_PREMIER` loaded twice gives the same indexes (no hidden state).
#[test]
fn reopening_replaces_the_dataset() {
    let mut ds = fresh();
    let before = ds.generation();
    assert_eq!(ds.open_file(&snapshot()).unwrap(), FileIntegrity::Valid);
    assert!(ds.generation() > before);
    assert_eq!(
        ds.get_card_ratings().len(),
        shared().get_card_ratings().len()
    );
    ds.clear();
    assert!(ds.get_card_ratings().is_empty() && ds.get_data_by_name(&["Rest in Peace"]).is_empty());
}

/// Loads every dataset under `$MTGA_SETS_DIR` (read-only) and checks the
/// indexes agree with each other.
#[test]
#[ignore = "needs MTGA_SETS_DIR pointing at a copy of the Sets folder"]
fn real_datasets_load_and_index() {
    let dir = std::env::var("MTGA_SETS_DIR").expect("set MTGA_SETS_DIR");
    let mut loaded = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if !path.to_string_lossy().ends_with("Data.json") {
            continue;
        }
        let mut ds = Dataset::detached(false, None);
        if ds.open_file(&path).unwrap() != FileIntegrity::Valid {
            continue;
        }
        for (id, card) in ds.get_card_ratings() {
            if !card.name_or_empty().is_empty() {
                let found = ds.get_data_by_name(&[card.name_or_empty()]);
                assert_eq!(found.len(), 1);
                assert!(
                    ds.get_ids_by_name(&[card.name_or_empty()]).len() == 1,
                    "{id}"
                );
            }
        }
        loaded += 1;
    }
    assert!(loaded > 0);
}
