import pytest
import os
import json
import datetime
import io
import time
import urllib.error
import urllib.request
from unittest.mock import patch
from src.limited_sets import (
    LimitedSets,
    SetInfo,
    SetDictionary,
    LIMITED_SETS_VERSION,
    REPLACE_PHRASE_DATE_SHIFT,
)

# Test data
SETS_FILE_LOCATION = os.path.join(os.getcwd(), "Temp", "unit_test_sets.json")
CHECKED_SETS_COMBINED = {
    "Through the Omenpaths": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["OM1"],
        start_date="2025-09-23",
        set_code="OM1",
        formats=[
            "PickTwoDraft",
            "PickTwoTradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PremierDraft",
            "TradDraft",
            "ContenderDraft",
        ],
    ),
    "Outlaws of Thunder Junction": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["OTJ"],
        start_date="2024-04-16",
        set_code="OTJ",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "Wilds of Eldraine": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["WOE"],
        start_date="2023-09-05",
        set_code="WOE",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "March of the Machine": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["MOM"],
        start_date="2023-04-18",
        set_code="MOM",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "March of the Machine: The Aftermath": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["MAT"],
        start_date="2023-05-09",
        set_code="MAT",
        formats=[
            "PremierDraft",
            "QuickDraft",
            "TradDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "Shadows over Innistrad Remastered": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["SIR"],
        start_date="2023-03-21",
        set_code="SIR",
        formats=[
            "PremierDraft",
            "TradDraft",
            "Sealed",
            "TradSealed",
            "QuickDraft",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "Phyrexia: All Will Be One": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["ONE"],
        start_date="2023-02-07",
        set_code="ONE",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "Alchemy: Phyrexia": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["Y23ONE"],
        start_date="2023-02-28",
        set_code="Y23ONE",
        formats=[
            "PremierDraft",
            "QuickDraft",
            "TradDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "The Brothers' War": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["BRO"],
        start_date="2022-11-15",
        set_code="BRO",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "Alchemy: The Brothers' War": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["Y23BRO"],
        start_date="2022-12-13",
        set_code="Y23BRO",
        formats=[
            "PremierDraft",
            "QuickDraft",
            "TradDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "CORE": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["CORE"],
        start_date="2021-03-26",
        set_code="CORE",
        formats=[
            "PremierDraft",
            "QuickDraft",
            "TradDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
}

CHECKED_SETS_SCRYFALL = {
    "Through the Omenpaths": SetInfo(
        arena=["ALL"], scryfall=[], seventeenlands=["OM1"]
    ),
    "Outlaws of Thunder Junction": SetInfo(
        arena=["ALL"], scryfall=[], seventeenlands=["OTJ"]
    ),
    "Wilds of Eldraine": SetInfo(arena=["ALL"], scryfall=[], seventeenlands=["WOE"]),
    "March of the Machine": SetInfo(arena=["ALL"], scryfall=[], seventeenlands=["MOM"]),
    "March of the Machine: The Aftermath": SetInfo(
        arena=["ALL"], scryfall=[], seventeenlands=["MAT"]
    ),
    "Shadows over Innistrad Remastered": SetInfo(
        arena=["ALL"], scryfall=[], seventeenlands=["SIR"]
    ),
    "Phyrexia: All Will Be One": SetInfo(
        arena=["ALL"], scryfall=[], seventeenlands=["ONE"]
    ),
    "Alchemy: Phyrexia": SetInfo(arena=["ALL"], scryfall=[], seventeenlands=["Y23ONE"]),
    "The Brothers' War": SetInfo(arena=["ALL"], scryfall=[], seventeenlands=["BRO"]),
    "Alchemy: The Brothers' War": SetInfo(
        arena=["ALL"], scryfall=[], seventeenlands=["Y23BRO"]
    ),
}

CHECKED_SETS_17LANDS = {
    "OM1": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["OM1"],
        start_date="2025-09-23",
        set_code="OM1",
        formats=[
            "PickTwoDraft",
            "PickTwoTradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PremierDraft",
            "TradDraft",
            "ContenderDraft",
        ],
    ),
    "Cube - Powered": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["Cube - Powered"],
        start_date=REPLACE_PHRASE_DATE_SHIFT,
        set_code="CUBE-POWERED",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "Cube": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["Cube"],
        start_date=REPLACE_PHRASE_DATE_SHIFT,
        set_code="CUBE",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "OTJ": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["OTJ"],
        start_date="2024-04-16",
        set_code="OTJ",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "WOE": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["WOE"],
        start_date="2023-09-05",
        set_code="WOE",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "MOM": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["MOM"],
        start_date="2023-04-18",
        set_code="MOM",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "MAT": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["MAT"],
        start_date="2023-05-09",
        set_code="MAT",
        formats=[
            "PremierDraft",
            "QuickDraft",
            "TradDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "SIR": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["SIR"],
        start_date="2023-03-21",
        set_code="SIR",
        formats=[
            "PremierDraft",
            "TradDraft",
            "Sealed",
            "TradSealed",
            "QuickDraft",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "ONE": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["ONE"],
        start_date="2023-02-07",
        set_code="ONE",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "Y23ONE": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["Y23ONE"],
        start_date="2023-02-28",
        set_code="Y23ONE",
        formats=[
            "PremierDraft",
            "QuickDraft",
            "TradDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "BRO": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["BRO"],
        start_date="2022-11-15",
        set_code="BRO",
        formats=[
            "PremierDraft",
            "TradDraft",
            "QuickDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
    "Y23BRO": SetInfo(
        arena=["ALL"],
        scryfall=[],
        seventeenlands=["Y23BRO"],
        start_date="2022-12-13",
        set_code="Y23BRO",
        formats=[
            "PremierDraft",
            "QuickDraft",
            "TradDraft",
            "Sealed",
            "TradSealed",
            "PickTwoDraft",
            "PickTwoTradDraft",
            "ContenderDraft",
        ],
    ),
}

TEST_SETS = {
    "Test1": SetInfo(
        arena=["aDfafdfasdf"],
        scryfall=[],
        seventeenlands=["ggdgdgsge"],
        start_date="111111111",
    ),
    "Test2": SetInfo(arena=[""], scryfall=["12345abdf"], seventeenlands=[""]),
}

INVALID_SETS = {
    "Test1": {"arena": "aDfafdfasdf", "scryfall": []},
    "Test2": {"arena": [""], "scryfall": [12345]},
    "Test3": {"start_date": ["111111111"]},
}

OLD_SETS_FORMAT = {
    "WOE": SetInfo(
        arena=["WOE", "WOT"], scryfall=["WOE", "WOT"], seventeenlands=["WOE"]
    ),
    "OTJ": SetInfo(
        arena=["OTJ", "BIG", "OTP", "SPG"],
        scryfall=["OTJ", "BIG", "OTP", "SPG"],
        seventeenlands=["OTJ"],
    ),
}

MOCK_URL_RESPONSE_17LANDS_FILTERS = b"""{
    "expansions":[
        "OM1",
        "MH3",
        "OTJ",
        "Y24OTJ",
        "MKM",
        "Y24MKM",
        "LCI",
        "Y24LCI",
        "WOE",
        "Y24WOE",
        "LTR",
        "MOM",
        "MAT",
        "SIR",
        "ONE",
        "Y23ONE",
        "BRO",
        "Y23BRO",
        "DMU",
        "Y23DMU",
        "HBG",
        "SNC",
        "Y22SNC",
        "NEO",
        "DBL",
        "VOW",
        "RAVM",
        "MID",
        "AFR",
        "STX",
        "CORE",
        "KHM",
        "KLR",
        "ZNR",
        "AKR",
        "M21",
        "IKO",
        "THB",
        "ELD",
        "Ravnica",
        "M20",
        "WAR",
        "M19",
        "DOM",
        "RIX",
        "GRN",
        "RNA",
        "KTK",
        "XLN",
        "Cube - Powered",
        "Cube",
        "Chaos"
    ],
    "start_dates":{
        "OM1":"2025-09-23T15:00:00Z",
        "2X2":"2022-07-08T00:00:00Z",
        "2XM":"2000-03-01T00:00:00Z",
        "AFR":"2021-07-08T00:00:00Z",
        "AKR":"2020-08-12T00:00:00Z",
        "BRO":"2022-11-15T15:00:00Z",
        "CLB":"2022-06-10T00:00:00Z",
        "CORE":"2021-03-26T00:00:00Z",
        "Chaos":"2024-06-03T18:31:12.496525Z",
        "Cube - Powered":"2025-10-03T14:04:46.735569Z",
        "Cube":"2024-06-03T18:31:12.496522Z",
        "DBL":"2022-01-28T00:00:00Z",
        "DMR":"2023-01-13T00:00:00Z",
        "DMU":"2022-09-01T15:00:00Z",
        "DOM":"2019-03-04T00:00:00Z",
        "ELD":"2019-09-23T00:00:00Z",
        "GRN":"2019-02-15T00:00:00Z",
        "HBG":"2022-07-07T15:00:00Z",
        "IKO":"2020-04-14T00:00:00Z",
        "KHM":"2021-01-27T00:00:00Z",
        "KLR":"2020-11-11T00:00:00Z",
        "KTK":"2014-09-26T00:00:00Z",
        "LCI":"2023-11-14T15:00:00Z",
        "LTR":"2023-06-20T15:00:00Z",
        "M19":"2019-03-29T00:00:00Z",
        "M20":"2019-06-29T00:00:00Z",
        "M21":"2020-06-24T00:00:00Z",
        "MAT":"2023-05-09T15:00:00Z",
        "MH1":"2000-04-01T00:00:00Z",
        "MH2":"2000-05-01T00:00:00Z",
        "MH3":"2024-06-11T15:00:00Z",
        "MID":"2021-09-16T00:00:00Z",
        "MKM":"2024-02-06T00:00:00Z",
        "MOM":"2023-04-18T15:00:00Z",
        "NEO":"2022-02-10T00:00:00Z",
        "ONE":"2023-02-07T15:00:00Z",
        "OTJ":"2024-04-16T15:00:00Z",
        "RAVM":"2021-10-29T00:00:00Z",
        "RIX":"2019-03-01T00:00:00Z",
        "RNA":"2019-01-17T00:00:00Z",
        "ROE":"2010-04-23T00:00:00Z",
        "Ravnica":"2024-06-03T18:31:12.496483Z",
        "SIR":"2023-03-21T15:00:00Z",
        "SNC":"2022-04-28T00:00:00Z",
        "STX":"2021-04-15T00:00:00Z",
        "THB":"2020-01-14T00:00:00Z",
        "TSR":"2000-02-01T00:00:00Z",
        "VOW":"2021-11-11T00:00:00Z",
        "WAR":"2019-04-22T00:00:00Z",
        "WOE":"2023-09-05T15:00:00Z",
        "XLN":"2000-06-01T00:00:00Z",
        "Y22SNC":"2022-06-02T15:00:00Z",
        "Y23BRO":"2022-12-13T15:00:00Z",
        "Y23DMU":"2022-10-06T15:00:00Z",
        "Y23ONE":"2023-02-28T15:00:00Z",
        "Y24LCI":"2023-12-05T15:00:00Z",
        "Y24MKM":"2024-03-05T15:00:00Z",
        "Y24OTJ":"2024-05-07T15:00:00Z",
        "Y24WOE":"2023-10-10T15:00:00Z",
        "ZNR":"2020-09-16T00:00:00Z"
    },
    "formats_by_expansion":{
        "AFR":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","DraftChallenge"],
        "AKR":["PremierDraft","Sealed"],
        "BLB":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","ArenaDirect_Sealed","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "BRO":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","DecathlonTradDraft","MidWeekQuickDraft","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "CORE":["PremierDraft"],"Chaos":["PremierDraft","TradDraft","DecathlonFinals2023","FIAB_Sealed","MidWeekSealed","PremierDraftRemixArtifacts"],
        "Cube":["PremierDraft","TradDraft","CubeSealed","DecathlonFinals2022","OpenDraft_D1_Bo1","OpenDraft_D1_Bo3","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3"],
        "Cube - Powered":["PremierDraft","TradDraft"],
        "DBL":["PremierDraft"],
        "DFT":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","ArenaDirect_Sealed","Emblem_QuickDraft","MidWeekQuickDraft","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "DMU":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","Esports_Draft","MidWeekQuickDraft","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "DOM":["PremierDraft","QuickDraft","Sealed","TradSealed","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","OpenSealed_D2_Bo3","OpenSealed_D2_Sealed1_Bo3","OpenSealed_D2_Sealed2_Bo3"],
        "DSK":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","ArenaDirect_Draft","ArenaDirect_Sealed","MidWeekQuickDraft","Omniscience_Draft","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "ELD":["PremierDraft","QuickDraft","Sealed","BotDraft","CompDraft"],
        "EOE":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","ArenaDirect_Sealed","MidWeekQuickDraft","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "FDN":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","ArenaDirect_Sealed","MidWeekSealed","Omniscience_Draft","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "FIN":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","ArenaDirect_Sealed","Emblem_QuickDraft","MidWeekQuickDraft","QualifierPlayInSealed"],
        "GRN":["PremierDraft","QuickDraft","Sealed"],
        "HBG":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Draft"],
        "IKO":["PremierDraft","TradDraft","QuickDraft","Sealed","CompDraft"],
        "KHM":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","MidWeekQuickDraft","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","OpenSealed_D2_Bo3"],
        "KLR":["PremierDraft","TradDraft","Sealed","DraftChallenge"],
        "KTK":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3"],
        "LCI":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","ArenaDirect_Sealed","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "LTR":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "M19":["PremierDraft","QuickDraft"],
        "M20":["PremierDraft","QuickDraft","Sealed","CompDraft"],
        "M21":["PremierDraft","TradDraft","QuickDraft","Sealed"],
        "MAT":["PremierDraft"],
        "MH3":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","ArenaDirect_Sealed","Esports_Draft","MidWeekQuickDraft","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed"],
        "MID":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","DraftChallenge","MidWeekSealed"],
        "MKM":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","Esports_Draft","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "MOM":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "NEO":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","DecathlonQuickDraft","OpenDraft_D2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3"],
        "OM1":["PickTwoDraft","PickTwoTradDraft","QuickDraft","Sealed","TradSealed","Emblem_QuickDraft","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "ONE":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","MidWeekQuickDraft","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "OTJ":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","ArenaDirect_Sealed","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "PIO":["PremierDraft","TradDraft","Sealed","TradSealed","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3"],
        "RAVM":["PremierDraft","Sealed"],
        "RIX":["PremierDraft","QuickDraft"],
        "RNA":["PremierDraft","QuickDraft","Sealed","CompDraft"],
        "Ravnica":["Sealed"],
        "SIR":["PremierDraft","TradDraft","Sealed","TradSealed","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3"],
        "SNC":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","OpenDraft_D2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Draft"],
        "STX":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","DraftChallenge","MidWeekQuickDraft","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","OpenSealed_D2_Bo3"],
        "TDM":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","ArenaDirect_Sealed","MidWeekQuickDraft","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3"],
        "THB":["PremierDraft","QuickDraft","Sealed","CompDraft"],
        "VOW":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","EsportsQualifierDraft_D1","EsportsQualifierDraft_D2","MidWeekQuickDraft","MidWeekSealed","OpenDraft_D1_Bo1","OpenDraft_D1_Bo3","OpenDraft_D2_Bo3"],
        "WAR":["PremierDraft","QuickDraft","Sealed","CompDraft"],
        "WOE":["PremierDraft","TradDraft","QuickDraft","Sealed","TradSealed","Esports_Draft","MidWeekSealed","OpenDraft_D2_Draft1_Bo3","OpenDraft_D2_Draft2B_Bo3","OpenDraft_D2_Draft2_Bo3","OpenSealed_D1_Bo1","OpenSealed_D1_Bo3","QualifierPlayInSealed","QualifierPlayInTradSealed","Qualifier_D1_Sealed","Qualifier_D2_Sealed"],
        "Y22SNC":["PremierDraft"],
        "Y23BRO":["PremierDraft"],
        "Y23DMU":["PremierDraft"],
        "Y23ONE":["PremierDraft"],
        "Y24LCI":["PremierDraft"],
        "Y24MKM":["PremierDraft"],
        "Y24OTJ":["PremierDraft"],
        "Y24WOE":["PremierDraft"],
        "Y25BLB":["PremierDraft"],
        "Y25DFT":["PremierDraft"],
        "Y25DSK":["PremierDraft"],
        "Y25EOE":["PremierDraft"],
        "Y25TDM":["PremierDraft"],
        "ZNR":["PremierDraft","TradDraft","QuickDraft","Sealed"]}
}"""

MOCK_URL_RESPONSE_SCRYFALL_SETS = b"""{
    "object":"list","has_more":false,"data": [
        {
            "object":"set",
            "code":"om1",
            "arena_code":"om1",
            "digital":true,
            "name":"Through the Omenpaths",
            "set_type":"expansion"
        },
        {
            "object":"set",
            "code":"mh3",
            "arena_code":"mh3",
            "digital":true,
            "name":"Modern Horizons 3",
            "set_type":"draft_innovation"
        },
        {
            "object":"set",
            "code":"otj",
            "arena_code":"otj",
            "digital":true,
            "name":"Outlaws of Thunder Junction",
            "set_type":"expansion"
        },
        {
            "object":"set",
            "code":"woe",
            "arena_code":"woe",
            "digital":true,
            "name":"Wilds of Eldraine",
            "set_type":"expansion"
        },
        {
            "object":"set",
            "code":"mom",
            "arena_code":"mom",
            "digital":true,
            "name":"March of the Machine",
            "set_type":"expansion"
        },
        {
            "object":"set",
            "code":"mom",
            "arena_code":"mom",
            "digital":true,
            "name":"March of the Machine",
            "set_type":"expansion"
        },
        {
            "object":"set",
            "code":"mat",
            "arena_code":"mat",
            "digital":true,
            "name":"March of the Machine: The Aftermath",
            "set_type":"expansion"
        },
        {
            "object":"set",
            "code":"sir",
            "arena_code":"sir",
            "digital":true,
            "name":"Shadows over Innistrad Remastered",
            "set_type":"masters"
        },
        {
            "object":"set",
            "code":"one",
            "arena_code":"one",
            "digital":true,
            "name":"Phyrexia: All Will Be One",
            "set_type":"expansion"
        },
        {
            "object":"set",
            "code":"yone",
            "digital":true,
            "parent_set_code":"one",
            "name":"Alchemy: Phyrexia",
            "block_code":"y23",
            "set_type":"alchemy"
        },
        {
            "object":"set",
            "code":"bro",
            "arena_code":"bro",
            "digital":true,
            "name":"The Brothers' War",
            "set_type":"expansion"
        },
        {
            "object":"set",
            "code":"ybro",
            "digital":true,
            "parent_set_code":"bro",
            "name":"Alchemy: The Brothers' War",
            "block_code":"y23",
            "set_type":"alchemy"
        }
    ]   
}"""


@pytest.fixture(name="limited_sets", scope="function")
def fixture_limited_sets():
    return LimitedSets(SETS_FILE_LOCATION)


def check_for_sets(sets_data, check_data):
    for key in check_data:
        assert key in sets_data
        assert check_data[key] == sets_data[key], f"SetInfo mismatch for set '{key}'"


@patch("src.limited_sets.urllib.request.urlopen")
@patch("src.limited_sets.LimitedSets._is_cache_valid", return_value=False)
def test_retrieve_limited_sets_success(mock_cache, mock_urlopen, limited_sets):
    mock_urlopen.return_value.read.side_effect = [
        MOCK_URL_RESPONSE_17LANDS_FILTERS,
        MOCK_URL_RESPONSE_SCRYFALL_SETS,
    ]
    if os.path.exists(SETS_FILE_LOCATION):
        os.remove(SETS_FILE_LOCATION)

    output_sets = limited_sets.retrieve_limited_sets()
    assert type(output_sets) == SetDictionary
    assert len(output_sets.data) > 0
    check_for_sets(output_sets.data, CHECKED_SETS_COMBINED)


@patch("src.limited_sets.urllib.request.urlopen")
def test_retrieve_scryfall_sets_success(mock_urlopen, limited_sets):
    # Mock the urlopen responses - 17Lands and then Scryfall
    mock_urlopen.return_value.read.side_effect = [
        MOCK_URL_RESPONSE_17LANDS_FILTERS,
        MOCK_URL_RESPONSE_SCRYFALL_SETS,
    ]
    output_sets = limited_sets.retrieve_scryfall_sets()

    assert type(output_sets) == SetDictionary
    assert len(output_sets.data) > 0

    check_for_sets(output_sets.data, CHECKED_SETS_SCRYFALL)


@patch("src.limited_sets.urllib.request.urlopen")
def test_retrieve_17lands_sets_success(mock_urlopen, limited_sets):
    # Mock the urlopen responses - 17Lands and then Scryfall
    mock_urlopen.return_value.read.side_effect = [
        MOCK_URL_RESPONSE_17LANDS_FILTERS,
        MOCK_URL_RESPONSE_SCRYFALL_SETS,
    ]
    output_sets = limited_sets.retrieve_17lands_sets()

    assert type(output_sets) == SetDictionary
    assert len(output_sets.data) > 0

    check_for_sets(output_sets.data, CHECKED_SETS_17LANDS)


def test_write_sets_file_success(limited_sets):
    if os.path.exists(SETS_FILE_LOCATION):
        os.remove(SETS_FILE_LOCATION)
        assert os.path.exists(SETS_FILE_LOCATION) == False

    test_data = SetDictionary(data=CHECKED_SETS_COMBINED, version=LIMITED_SETS_VERSION)

    result = limited_sets.write_sets_file(test_data)

    assert result == True
    assert os.path.exists(SETS_FILE_LOCATION) == True


def test_read_sets_file_success(limited_sets):
    assert os.path.exists(SETS_FILE_LOCATION) == True

    output_sets, result = limited_sets.read_sets_file()

    assert result == True
    assert type(output_sets) == SetDictionary
    assert len(output_sets.data) > 0

    check_for_sets(output_sets.data, CHECKED_SETS_COMBINED)


@patch("src.limited_sets.urllib.request.urlopen")
@patch("src.limited_sets.LimitedSets._is_cache_valid", return_value=False)
def test_write_sets_file_append_success(mock_cache, mock_urlopen, limited_sets):
    mock_urlopen.return_value.read.side_effect = [
        MOCK_URL_RESPONSE_17LANDS_FILTERS,
        MOCK_URL_RESPONSE_SCRYFALL_SETS,
    ]

    if os.path.exists(SETS_FILE_LOCATION):
        os.remove(SETS_FILE_LOCATION)

    test_data = SetDictionary(data=CHECKED_SETS_COMBINED, version=LIMITED_SETS_VERSION)
    del test_data.data["March of the Machine"]

    for key, value in TEST_SETS.items():
        test_data.data[key] = value

    result = limited_sets.write_sets_file(test_data)
    assert result == True

    output_sets = limited_sets.retrieve_limited_sets()
    assert len(output_sets.data) > 0


def test_write_sets_file_fail_wrong_type(limited_sets):
    if os.path.exists(SETS_FILE_LOCATION):
        os.remove(SETS_FILE_LOCATION)
        assert os.path.exists(SETS_FILE_LOCATION) == False

    test_data = {}

    result = limited_sets.write_sets_file(test_data)

    assert result == False
    assert os.path.exists(SETS_FILE_LOCATION) == False


def test_read_sets_file_fail_invalid_fields(limited_sets):
    if os.path.exists(SETS_FILE_LOCATION):
        os.remove(SETS_FILE_LOCATION)
        assert os.path.exists(SETS_FILE_LOCATION) == False

    test_data = INVALID_SETS

    expected_result = SetDictionary(version=LIMITED_SETS_VERSION)

    with open(SETS_FILE_LOCATION, "w", encoding="utf-8", errors="replace") as file:
        json.dump(test_data, file, ensure_ascii=False, indent=4)

    output_sets, result = limited_sets.read_sets_file()

    assert result == False
    assert output_sets == expected_result


@patch("src.limited_sets.urllib.request.urlopen")
@patch("src.limited_sets.LimitedSets._is_cache_valid", return_value=False)
def test_overwrite_old_sets(mock_cache, mock_urlopen, limited_sets):
    test_data = SetDictionary(data=OLD_SETS_FORMAT)
    assert limited_sets.write_sets_file(test_data)
    mock_urlopen.return_value.read.side_effect = [
        MOCK_URL_RESPONSE_17LANDS_FILTERS,
        MOCK_URL_RESPONSE_SCRYFALL_SETS,
    ]
    output_sets = limited_sets.retrieve_limited_sets()
    check_for_sets(output_sets.data, CHECKED_SETS_COMBINED)


@patch("src.limited_sets.urllib.request.urlopen")
@patch("src.limited_sets.LimitedSets._is_cache_valid", return_value=False)
def test_substitute_string_latest(mock_cache, mock_urlopen, limited_sets):
    test_data = SetDictionary()
    assert limited_sets.write_sets_file(test_data)
    test_response = b'{"expansions":["MKM","OTJ"],"start_dates":{"MKM":"2024-02-06T00:00:00Z", "OTJ":"2024-04-16T15:00:00Z"},"formats_by_expansion":{"MKM":["PremierDraft"],"OTJ":["PremierDraft"]}}'
    mock_urlopen.return_value.read.side_effect = [
        test_response,
        MOCK_URL_RESPONSE_SCRYFALL_SETS,
    ]
    output_sets = limited_sets.retrieve_limited_sets()
    assert output_sets.special_events[0].set_code == "MKM"


@patch("src.limited_sets.urllib.request.urlopen")
@patch("src.limited_sets.LimitedSets._is_cache_valid", return_value=False)
def test_substitute_string_date_shift(mock_cache, mock_urlopen, limited_sets):
    test_data = SetDictionary()
    assert limited_sets.write_sets_file(test_data)
    mock_urlopen.return_value.read.side_effect = [
        MOCK_URL_RESPONSE_17LANDS_FILTERS,
        MOCK_URL_RESPONSE_SCRYFALL_SETS,
    ]
    with patch("src.limited_sets.datetime.date") as mock_date:
        mock_date.today.return_value = datetime.date(2024, 5, 15)
        mock_date.min = datetime.date.min
        output_sets = limited_sets.retrieve_limited_sets()
    assert "Cube" in output_sets.data


def _network(failing=(), *, missing_filter=None, paginated=False):
    """Serve a small set list, optionally failing a host or the second page."""
    filters = {
        "expansions": ["OTJ"],
        "start_dates": {"OTJ": "2024-04-16T00:00:00Z"},
        "formats_by_expansion": {"OTJ": ["PremierDraft"]},
    }
    sets = {
        "has_more": False,
        "data": [
            {
                "name": "Outlaws of Thunder Junction",
                "code": "otj",
                "set_type": "expansion",
                "digital": False,
            }
        ],
    }

    if missing_filter:
        del filters[missing_filter]
    next_page = "https://api.scryfall.com/sets?page=2"
    if paginated:
        sets.update(has_more=True, next_page=next_page)

    def urlopen(request, **kwargs):
        host = "17lands" if "17lands.com" in request.full_url else "scryfall"
        if request.full_url == next_page:
            if "page2" in failing:
                raise urllib.error.URLError("page 2 unavailable")
            return io.BytesIO(MOCK_URL_RESPONSE_SCRYFALL_SETS)
        if host in failing:
            raise urllib.error.URLError("unreachable")
        return io.BytesIO(json.dumps(filters if host == "17lands" else sets).encode())

    return patch("src.limited_sets.urllib.request.urlopen", side_effect=urlopen)


@patch("src.limited_sets.time.sleep")
@pytest.mark.parametrize("failing", [("17lands",), ("scryfall",), ("17lands", "scryfall")])
def test_failed_fetch_is_retried_on_the_next_start(mock_sleep, failing, tmp_path):
    path = str(tmp_path / "sets.json")
    with _network(failing):
        assert not LimitedSets(path).retrieve_limited_sets().data

    with _network():
        sets = LimitedSets(path).retrieve_limited_sets()

    assert list(sets.data) == ["Outlaws of Thunder Junction"]


@patch("src.limited_sets.time.sleep")
def test_failed_fetch_keeps_the_expired_list_and_does_not_renew_it(mock_sleep, tmp_path):
    path = str(tmp_path / "sets.json")
    with _network():
        LimitedSets(path).retrieve_limited_sets()
    two_days_ago = time.time() - 2 * 86400
    os.utime(path, (two_days_ago, two_days_ago))

    with _network(("17lands", "scryfall")):
        sets = LimitedSets(path).retrieve_limited_sets()

    assert list(sets.data) == ["Outlaws of Thunder Junction"]
    assert not LimitedSets(path)._is_cache_valid()


@pytest.mark.parametrize(
    "content",
    [
        "",
        json.dumps({"version": LIMITED_SETS_VERSION, "data": {}}),
        json.dumps({"version": LIMITED_SETS_VERSION - 1, "data": {}}),
    ],
    ids=["damaged", "empty list", "older version"],
)
def test_unusable_cache_is_fetched_again(content, tmp_path):
    path = tmp_path / "sets.json"
    path.write_text(content, encoding="utf-8")

    with _network():
        sets = LimitedSets(str(path)).retrieve_limited_sets()

    assert list(sets.data) == ["Outlaws of Thunder Junction"]


def test_fresh_cache_is_used_without_a_request(tmp_path):
    path = str(tmp_path / "sets.json")
    with _network():
        LimitedSets(path).retrieve_limited_sets()

    with _network() as urlopen:
        sets = LimitedSets(path).retrieve_limited_sets()

    urlopen.assert_not_called()
    assert list(sets.data) == ["Outlaws of Thunder Junction"]


@pytest.mark.parametrize(
    "failure",
    [
        {"missing_filter": "start_dates"},
        {"missing_filter": "formats_by_expansion"},
        {"paginated": True, "failing": ("page2",)},
    ],
    ids=["missing dates", "missing formats", "failed second page"],
)
@patch("src.limited_sets.time.sleep")
def test_partial_fetch_preserves_cache_until_a_healthy_restart(
    mock_sleep, tmp_path, failure
):
    path = tmp_path / "sets.json"
    old = SetDictionary(latest_set="MKM", data={"MKM": SetInfo(set_code="MKM")})
    assert LimitedSets(path).write_sets_file(old)
    two_days_ago = time.time() - 2 * 86400
    os.utime(path, (two_days_ago, two_days_ago))
    contents, modified = path.read_bytes(), path.stat().st_mtime_ns

    with _network(**failure):
        fallback = LimitedSets(path).retrieve_limited_sets()

    assert path.stat().st_mtime_ns == modified
    assert path.read_bytes() == contents
    assert fallback.data == old.data
    assert fallback.latest_set == "MKM"
    assert fallback.special_events[0].set_code == "MKM"

    with _network(paginated=True):
        recovered = LimitedSets(path).retrieve_limited_sets()
    assert recovered.latest_set == "OTJ"
    assert "Wilds of Eldraine" in recovered.data  # Only on the second page
    assert recovered.data["Outlaws of Thunder Junction"].start_date == "2024-04-16"
    assert LimitedSets(path)._is_cache_valid()


def test_refresh_repairs_incomplete_metadata_without_losing_custom_sets(tmp_path):
    path = tmp_path / "sets.json"
    name = "Outlaws of Thunder Junction"
    old = SetDictionary(data={name: OLD_SETS_FORMAT["OTJ"], **TEST_SETS})
    assert LimitedSets(path).write_sets_file(old)
    two_days_ago = time.time() - 2 * 86400
    os.utime(path, (two_days_ago, two_days_ago))

    with _network():
        LimitedSets(path).retrieve_limited_sets()

    cached, success = LimitedSets(path).read_sets_file()
    assert success
    otj = cached.data[name]
    assert otj.start_date == "2024-04-16"
    assert "PremierDraft" in otj.formats
    assert otj.set_code == "OTJ"
    assert otj.arena == ["OTJ", "BIG", "OTP", "SPG"]
    assert otj.scryfall == ["OTJ", "BIG", "OTP", "SPG"]
    assert cached.data["Test1"].arena == ["aDfafdfasdf"]


@patch("src.limited_sets.time.sleep")
@patch("src.limited_sets.urllib.request.urlopen")
def test_paginated_retry_discards_the_failed_attempt(urlopen, mock_sleep, tmp_path):
    first_page = {
        "has_more": True,
        "next_page": "https://api.scryfall.com/sets?page=2",
        "data": [{"name": "Obsolete", "code": "old", "set_type": "expansion"}],
    }
    urlopen.side_effect = [
        io.BytesIO(json.dumps(first_page).encode()),
        urllib.error.URLError("interrupted"),
        io.BytesIO(MOCK_URL_RESPONSE_SCRYFALL_SETS),
    ]

    sets = LimitedSets(tmp_path / "sets.json").retrieve_scryfall_sets()

    assert "Obsolete" not in sets.data
    assert "Outlaws of Thunder Junction" in sets.data
    assert urlopen.call_args.args[0].full_url == "https://api.scryfall.com/sets"


@pytest.mark.parametrize(
    "bad_fields",
    [
        {"expansions": "OTJ"},
        {"start_dates": []},
        {"start_dates": {}},
        {"formats_by_expansion": {}},
        {"formats_by_expansion": {"OTJ": "Draft"}},
    ],
)
@patch("src.limited_sets.urllib.request.urlopen")
def test_malformed_filters_are_discarded_on_retry(urlopen, bad_fields, tmp_path):
    filters = {
        "expansions": ["OTJ"],
        "start_dates": {"OTJ": "2024-04-16T00:00:00Z"},
        "formats_by_expansion": {"OTJ": ["PremierDraft"]},
        **bad_fields,
    }
    urlopen.side_effect = [
        io.BytesIO(json.dumps(filters).encode()),
        io.BytesIO(MOCK_URL_RESPONSE_17LANDS_FILTERS),
    ]
    sets = LimitedSets(tmp_path / "sets.json").retrieve_17lands_sets(wait=0)
    assert "OM1" in sets.data
    assert sets.data["OTJ"].start_date == "2024-04-16"
    assert sets.data["OTJ"].formats[0] == "PremierDraft"


@patch("src.limited_sets.urllib.request.urlopen")
def test_refresh_restores_rolling_cube_dates_in_an_older_cache(urlopen, tmp_path):
    path = tmp_path / "sets.json"
    cube = SetInfo(seventeenlands=["Cube"], start_date="2020-01-01")
    assert LimitedSets(path).write_sets_file(SetDictionary(data={"Cube": cube}))
    two_days_ago = time.time() - 2 * 86400
    os.utime(path, (two_days_ago, two_days_ago))
    urlopen.side_effect = [
        io.BytesIO(MOCK_URL_RESPONSE_17LANDS_FILTERS),
        io.BytesIO(MOCK_URL_RESPONSE_SCRYFALL_SETS),
    ]

    refreshed = LimitedSets(path).retrieve_limited_sets()

    expected = datetime.date.today() - datetime.timedelta(days=30)
    assert refreshed.data["Cube"].start_date == expected.isoformat()
    cached, _ = LimitedSets(path).read_sets_file()
    assert cached.data["Cube"].start_date == REPLACE_PHRASE_DATE_SHIFT


def test_cached_set_list_does_not_load_certificates(tmp_path):
    """Loading the certificates is slow and only network requests need them."""
    sets_file = str(tmp_path / "sets.json")
    LimitedSets(sets_file).write_sets_file(SetDictionary(data=CHECKED_SETS_COMBINED))

    with patch("src.limited_sets.ssl.create_default_context") as create_context:
        result = LimitedSets(sets_file).retrieve_limited_sets()

    assert result.data
    create_context.assert_not_called()
