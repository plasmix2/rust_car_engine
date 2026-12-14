// The game's stages, for the control panel's map picker. Same ids and names as src/stages.rs:
// a test in the game (`panel_knows_every_stage`) fails if a stage is missing here. The pictures
// are the game's own stage pictures (assets/stages), served at /panel/map/<id>.jpg.

import stage1Pic from "../../assets/stages/stage1_1.jpg";
import ridgePic from "../../assets/stages/ridge_1.jpg";
import sunsetPic from "../../assets/stages/sunset_1.jpg";
import midnightPic from "../../assets/stages/midnight_1.jpg";
import stormPic from "../../assets/stages/storm_1.jpg";
import frozenPic from "../../assets/stages/frozen_1.jpg";
import coastPic from "../../assets/stages/coast_1.jpg";
import islandPic from "../../assets/stages/island_1.jpg";
import horseshoePic from "../../assets/stages/horseshoe_1.jpg";
import serpentPic from "../../assets/stages/serpent_1.jpg";
import rocksPic from "../../assets/stages/rocks_1.jpg";
import openworldPic from "../../assets/stages/openworld_1.jpg";

export const STAGES: { id: string; name: string }[] = [
  { id: "stage1", name: "PINE FOREST" },
  { id: "ridge", name: "RIDGE SPRINT" },
  { id: "sunset", name: "SUNSET TARMAC" },
  { id: "midnight", name: "MIDNIGHT WOODS" },
  { id: "storm", name: "STORM RUN" },
  { id: "frozen", name: "FROZEN PASS" },
  { id: "coast", name: "OCEAN ROAD" },
  { id: "island", name: "ISLAND LOOP" },
  { id: "horseshoe", name: "HORSESHOE CANYON" },
  { id: "serpent", name: "SERPENT VALLEY" },
  { id: "rocks", name: "ROCK GARDEN" },
  { id: "openworld", name: "APEX ISLAND" },
];

export const PICTURES: Record<string, ArrayBuffer> = {
  stage1: stage1Pic,
  ridge: ridgePic,
  sunset: sunsetPic,
  midnight: midnightPic,
  storm: stormPic,
  frozen: frozenPic,
  coast: coastPic,
  island: islandPic,
  horseshoe: horseshoePic,
  serpent: serpentPic,
  rocks: rocksPic,
  openworld: openworldPic,
};
