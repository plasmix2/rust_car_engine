// The game's stages, for the control panel's map picker. Same ids and names as src/stages.rs:
// a test in the game (`panel_knows_every_stage`) fails if a stage is missing here. The pictures
// are the game's own stage pictures (assets/stages), served at /panel/map/<id>.jpg.

import openworldPic from "../../assets/stages/openworld_1.jpg";

export const STAGES: { id: string; name: string }[] = [
  { id: "openworld", name: "TEST ISLAND" },
];

export const PICTURES: Record<string, ArrayBuffer> = {
  openworld: openworldPic,
};
