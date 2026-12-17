use super::*;

pub(super) struct Pulse {
    pub base: Vec<u8>,
    pub data: Vec<u8>,
    pub idle: Vec<u8>,
    pub hold: Duration,
    pub started: Option<Instant>,
    pub done: std::sync::mpsc::Sender<()>,
}

pub(super) enum Transmission {
    Idle,
    Assert,
    Deassert,
}

pub(super) fn prepare(
    output: &[u8],
    pulse: Option<&Pulse>,
    now: Instant,
    target: &mut [u8],
) -> Transmission {
    let (bytes, transmission) = match pulse {
        Some(pulse) if !pulse.started.is_some_and(|start| now - start >= pulse.hold) => {
            (pulse.data.as_slice(), Transmission::Assert)
        }
        Some(pulse) => (pulse.idle.as_slice(), Transmission::Deassert),
        None => (output, Transmission::Idle),
    };
    target.copy_from_slice(bytes);
    transmission
}

pub(super) fn sent(
    pending: &mut Option<Pulse>,
    output: &Mutex<Vec<u8>>,
    transmission: Transmission,
    stamp: Instant,
) {
    match transmission {
        Transmission::Idle => {}
        Transmission::Assert => {
            if let Some(pulse) = pending {
                pulse.started.get_or_insert(stamp);
            }
        }
        Transmission::Deassert => {
            if let Some(pulse) = pending.take() {
                *output.lock().unwrap() = pulse.idle;
                let _ = pulse.done.send(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulse_durations_start_at_send_and_ack_requires_local_idle_send() {
        let now = Instant::now();
        let hold = Duration::from_millis(40);
        let (done, result) = std::sync::mpsc::channel();
        let mut pulse = Some(Pulse {
            base: vec![0, 4],
            data: vec![2, 5],
            idle: vec![0, 5],
            hold,
            started: None,
            done,
        });
        let output = Mutex::new(vec![0, 4]);
        let mut bytes = [0; 2];

        let sent_at = now + Duration::from_secs(1);
        let assert = prepare(&[0, 4], pulse.as_ref(), sent_at, &mut bytes);
        assert!(matches!(assert, Transmission::Assert));
        assert_eq!(bytes, [2, 5]);
        sent(&mut pulse, &output, assert, sent_at);

        let still_asserted = prepare(
            &[0, 4],
            pulse.as_ref(),
            sent_at + hold - Duration::from_millis(1),
            &mut bytes,
        );
        assert!(matches!(still_asserted, Transmission::Assert));
        assert!(result.try_recv().is_err());

        let idle = prepare(&[0, 4], pulse.as_ref(), sent_at + hold, &mut bytes);
        assert!(matches!(idle, Transmission::Deassert));
        assert_eq!(bytes, [0, 5]);
        assert!(result.try_recv().is_err());
        sent(&mut pulse, &output, idle, sent_at + hold);
        assert_eq!(result.try_recv().unwrap(), ());
        assert!(pulse.is_none());
        assert_eq!(*output.lock().unwrap(), [0, 5]);
    }
}
