//! When to pause at home, on a trusted network (ADR-008): the same decision as the `ztnet` command on
//! Linux and the Android app, checked by `spec/trusted/vectors.json`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The member's on/off switch. Only the member turns it.
    On,
    Off,
    /// The network or a setting changed.
    Network,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event<'a> {
    pub kind: Kind,
    /// Pause At Home is on.
    pub enabled: bool,
    pub running: bool,
    /// Empty without a network, `-` on one that is not trusted, otherwise the trusted network's
    /// name.
    pub current: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Nothing,
    Down,
    Up,
}

/// `paused` is the trusted network it is paused on, or empty. Returns the next one and what to do.
pub fn step(paused: &str, event: Event) -> (String, Action) {
    let Event {
        kind,
        enabled,
        running,
        current,
    } = event;
    let here = enabled && !current.is_empty() && current != "-";
    let waiting = kind == Kind::On || !paused.is_empty();
    match kind {
        Kind::Off => (String::new(), Action::Down),
        _ if here && running => (current.into(), Action::Down),
        _ if here && waiting => (current.into(), Action::Nothing),
        Kind::On => (String::new(), Action::Up),
        Kind::Network if enabled && current.is_empty() => (paused.into(), Action::Nothing),
        Kind::Network if waiting && !running => (String::new(), Action::Up),
        Kind::Network => (String::new(), Action::Nothing),
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    struct State {
        #[serde(default)]
        paused: String,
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

    #[test]
    fn follows_the_shared_vectors() {
        let vectors: Vectors =
            serde_json::from_str(include_str!("../../../spec/trusted/vectors.json"))
                .expect("vectors");
        assert!(!vectors.cases.is_empty());
        for case in vectors.cases {
            let event = Event {
                kind: match case.event.kind.as_str() {
                    "on" => Kind::On,
                    "off" => Kind::Off,
                    _ => Kind::Network,
                },
                enabled: case.event.enabled,
                running: case.event.running,
                current: &case.event.current,
            };
            let action = match case.expect.action.as_str() {
                "down" => Action::Down,
                "up" => Action::Up,
                _ => Action::Nothing,
            };
            assert_eq!(
                step(&case.state.paused, event),
                (case.expect.state.paused, action),
                "{}",
                case.name
            );
        }
    }
}
