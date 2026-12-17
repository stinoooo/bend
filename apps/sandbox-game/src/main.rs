use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct SandboxSave {
    format: String,
    version: u8,
    health: i32,
    stamina: i32,
    currency: i32,
    experience: i32,
    movement_speed: f32,
    resource_consumption: f32,
    inventory: Vec<String>,
    turn: u64,
}

impl Default for SandboxSave {
    fn default() -> Self {
        Self {
            format: "bend-sandbox-save".into(),
            version: 1,
            health: 100,
            stamina: 100,
            currency: 0,
            experience: 0,
            movement_speed: 1.0,
            resource_consumption: 1.0,
            inventory: vec![],
            turn: 0,
        }
    }
}

impl SandboxSave {
    fn validate(&self) -> Result<(), String> {
        if self.format != "bend-sandbox-save" || self.version != 1 {
            return Err("Unsupported save format".into());
        }
        if !(0..=100).contains(&self.health)
            || !(0..=100).contains(&self.stamina)
            || self.currency < 0
            || self.experience < 0
        {
            return Err("Save values are out of range".into());
        }
        if !self.movement_speed.is_finite()
            || !(0.1..=5.0).contains(&self.movement_speed)
            || !self.resource_consumption.is_finite()
            || !(0.1..=5.0).contains(&self.resource_consumption)
        {
            return Err("Movement or consumption is out of range".into());
        }
        if self.inventory.len() > 100 || self.inventory.iter().any(|item| item.len() > 50) {
            return Err("Inventory is too large".into());
        }
        Ok(())
    }

    fn travel(&mut self) {
        let cost = (15.0 * self.resource_consumption).round() as i32;
        if self.stamina < cost {
            println!("Too tired to travel. Rest first.");
            return;
        }
        self.stamina -= cost;
        self.experience += 5;
        self.turn += 1;
        println!("You crossed the ridge. +5 experience, -{cost} stamina.");
    }

    fn gather(&mut self) {
        if self.stamina < 10 {
            println!("Too tired to gather. Rest first.");
            return;
        }
        self.stamina -= 10;
        self.currency += 3;
        self.inventory.push("stone shard".into());
        self.turn += 1;
        println!("You found a stone shard and 3 tokens.");
    }

    fn rest(&mut self) {
        self.stamina = (self.stamina + 30).min(100);
        self.health = (self.health + 10).min(100);
        self.turn += 1;
        println!("You rested beside the campfire.");
    }
}

fn valid_path(path: &str) -> Result<&Path, String> {
    let path = Path::new(path);
    if path
        .extension()
        .is_none_or(|ext| !ext.eq_ignore_ascii_case("bendsave"))
    {
        return Err("Use a .bendsave path".into());
    }
    Ok(path)
}

fn save(state: &SandboxSave, path: &str) -> Result<(), String> {
    state.validate()?;
    let path = valid_path(path)?;
    let data = serde_json::to_vec_pretty(state).map_err(|error| error.to_string())?;
    fs::write(path, data).map_err(|error| error.to_string())
}

fn load(path: &str) -> Result<SandboxSave, String> {
    let path = valid_path(path)?;
    let data = fs::read(path).map_err(|error| error.to_string())?;
    if data.len() > 1024 * 1024 {
        return Err("Save file is too large".into());
    }
    let state: SandboxSave = serde_json::from_slice(&data).map_err(|error| error.to_string())?;
    state.validate()?;
    Ok(state)
}

// Reallocate on load so pointer investigations can exercise address changes.
#[allow(clippy::replace_box)]
fn main() {
    println!("Bend Sandbox Game — an original offline development target");
    println!("Commands: status, travel, gather, rest, save <file.bendsave>, load <file.bendsave>, help, quit");
    let mut state = Box::new(SandboxSave::default());
    // A distinct heap value gives Bend Lab a controlled memory target without touching save data.
    let lab_probe = Box::new(0x1A2B_3C4D_i32);
    loop {
        print!("sandbox> ");
        if io::stdout().flush().is_err() {
            break;
        }
        let mut line = String::new();
        if io::stdin().read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let line = line.trim();
        let (command, argument) = line.split_once(' ').unwrap_or((line, ""));
        match command {
            "status" => println!("Turn {} | health {} | stamina {} | tokens {} | experience {} | speed {:.1} | consumption {:.1} | inventory {:?} | lab probe {}", state.turn, state.health, state.stamina, state.currency, state.experience, state.movement_speed, state.resource_consumption, state.inventory, lab_probe),
            "travel" => state.travel(),
            "gather" => state.gather(),
            "rest" => state.rest(),
            "save" => match save(&state, argument) { Ok(()) => println!("Saved to {argument}"), Err(error) => eprintln!("Save failed: {error}") },
            "load" => match load(argument) { Ok(loaded) => { state = Box::new(loaded); println!("Save loaded") }, Err(error) => eprintln!("Load failed: {error}") },
            "help" => println!("status, travel, gather, rest, save <file.bendsave>, load <file.bendsave>, quit"),
            "quit" | "exit" => break,
            "" => {},
            _ => println!("Unknown command. Type help."),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_change_state_predictably() {
        let mut state = SandboxSave::default();
        state.travel();
        state.gather();
        state.rest();
        assert_eq!(
            (state.stamina, state.currency, state.experience, state.turn),
            (100, 3, 5, 3)
        );
        assert_eq!(state.inventory, vec!["stone shard"]);
    }

    #[test]
    fn invalid_save_is_rejected() {
        let mut state = SandboxSave {
            movement_speed: f32::NAN,
            ..SandboxSave::default()
        };
        assert!(state.validate().is_err());
        state.movement_speed = 1.0;
        state.version = 2;
        assert!(state.validate().is_err());
    }
}
