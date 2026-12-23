//! When to pause on a trusted network (ADR-008): the same decision as the `ztnet` command on
//! Linux and the Android app, checked by `spec/trusted/vectors.json`.

/// What is paused, and where the member chose Connect Anyway: names of trusted networks, or
/// empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub paused: String,
    pub anyway: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The member turned the network on or off.
    On,
    Off,
    /// The network or a setting changed.
    Network {
        enabled: bool,
        running: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Down,
    Up,
}

/// `current` is empty without a network, `-` on one that is not trusted, otherwise the trusted
/// network's name.
pub fn step(memory: &Memory, event: Event, current: &str) -> (Memory, Action) {
    let trusted = !current.is_empty() && current != "-";
    let here = || if trusted { current } else { "" }.to_string();
    let (enabled, running) = match event {
        Event::On => {
            let anyway = here();
            let paused = String::new();
            return (Memory { paused, anyway }, Action::Nothing);
        }
        Event::Off => return (Memory::default(), Action::Nothing),
        Event::Network { enabled, running } => (enabled, running),
    };
    let mut next = memory.clone();
    if !current.is_empty() && current != next.anyway {
        next.anyway.clear();
    }
    if !next.paused.is_empty() {
        if running {
            // Someone turned it on elsewhere.
            next.paused.clear();
            if trusted {
                next.anyway = here();
            }
        } else if !enabled || current == "-" {
            next.paused.clear();
            return (next, Action::Up);
        } else if trusted {
            next.paused = here();
        }
    } else if enabled && trusted && running && next.anyway != current {
        next.paused = here();
        return (next, Action::Down);
    }
    (next, Action::Nothing)
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    struct State {
        #[serde(default)]
        paused: String,
        #[serde(default)]
        anyway: String,
    }

    #[derive(Deserialize)]
    struct Change {
        kind: String,
        #[serde(default)]
        enabled: bool,
        #[serde(default)]
        current: String,
        #[serde(default)]
        running: bool,
    }

    #[derive(Deserialize)]
    struct Expect {
        state: State,
        action: String,
    }

    #[derive(Deserialize)]
    struct Case {
        name: String,
        state: State,
        event: Change,
        expect: Expect,
    }

    #[derive(Deserialize)]
    struct Vectors {
        cases: Vec<Case>,
    }

    fn memory(state: State) -> Memory {
        Memory {
            paused: state.paused,
            anyway: state.anyway,
        }
    }

    #[test]
    fn follows_the_shared_vectors() {
        let vectors: Vectors =
            serde_json::from_str(include_str!("../../../spec/trusted/vectors.json"))
                .expect("vectors");
        assert!(!vectors.cases.is_empty());
        for case in vectors.cases {
            let event = match case.event.kind.as_str() {
                "on" => Event::On,
                "off" => Event::Off,
                _ => Event::Network {
                    enabled: case.event.enabled,
                    running: case.event.running,
                },
            };
            let action = match case.expect.action.as_str() {
                "down" => Action::Down,
                "up" => Action::Up,
                _ => Action::Nothing,
            };
            assert_eq!(
                step(&memory(case.state), event, &case.event.current),
                (memory(case.expect.state), action),
                "{}",
                case.name
            );
        }
    }
}
