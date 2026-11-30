//! Linux (Steam Deck): controllers reach the game through Proton/Steam Input,
//! so there is no DirectInput list to pick from.

use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Controller {
    pub guid: String,
    pub name: String,
}

pub fn list() -> Result<Vec<Controller>, String> {
    Err("Choosing a controller isn't available on Linux. Steam Input passes your controller to the game.".into())
}
