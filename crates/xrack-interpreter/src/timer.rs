use crate::*;
use xrack_runtime::ItemKind;
use xrack_runtime::{TimerCommand, TimerConfig, TimerRegistration, TimerTick};

impl Instance {
    fn timer_running(&self, timer: &Element) -> Result<bool> {
        Ok(self.control_value(timer, "running")? == Some(Value::Bool(true)))
    }

    fn timer_config(&self, timer: &Element) -> Result<Option<TimerConfig>> {
        if matches!(timer.visual, Visual::Builtin(ItemKind::GameClock)) {
            if !self.timer_running(timer)? {
                return Ok(None);
            }
            let read = |name, default| -> Result<i64> {
                Ok(match self.binding_value(timer, name)? {
                    Some(Value::Int(value)) => value,
                    _ => default,
                })
            };
            let rate = read("steps-per-second", TimerConfig::DEFAULT_GAME_RATE)?;
            let max_steps = read("max-steps-per-frame", TimerConfig::DEFAULT_GAME_MAX_STEPS)?;
            let initial_tick = read("initial-tick", 0)?;
            let time_scale = match self.binding_value(timer, "time-scale")? {
                Some(Value::Float(value)) => value,
                _ => TimerConfig::DEFAULT_GAME_TIME_SCALE,
            };
            return Ok(Some(
                TimerConfig::scaled_fixed_step(rate, max_steps, time_scale)
                    .with_initial_tick(initial_tick),
            ));
        }
        if matches!(timer.visual, Visual::Builtin(ItemKind::FrameAnimation)) {
            if !self.timer_running(timer)? {
                return Ok(None);
            }
            return Ok(Some(
                if self.binding_value(timer, "canvas-offscreen")? == Some(Value::Bool(true)) {
                    TimerConfig::hidden_frame()
                } else {
                    TimerConfig::frame()
                },
            ));
        }
        TimerConfig::try_read(
            || self.timer_running(timer),
            || {
                Ok(match self.binding_value(timer, "interval")? {
                    Some(Value::Int(milliseconds)) => milliseconds,
                    _ => 1000,
                })
            },
            || Ok(self.binding_value(timer, "repeat")? == Some(Value::Bool(true))),
            || Ok(self.binding_value(timer, "triggered-on-start")? == Some(Value::Bool(true))),
        )
    }

    pub(crate) fn timer_command(&self, target: &str, command: TimerCommand) -> Result<()> {
        let (owner, timer) = self.element_owner(target)?;
        let slot = owner.timer_slot(&timer.key)?;
        slot.try_command(
            command,
            || owner.timer_running(timer),
            |running| {
                owner
                    .set_control_value(timer, "running", running.into())
                    .map(|_| ())
            },
        )
    }

    pub(crate) fn game_clock_tick(&self, target: &str) -> Result<i64> {
        let (owner, timer) = self.element_owner(target)?;
        Ok(owner.timer_slot(&timer.key)?.fixed_tick())
    }

    pub(crate) fn timer_registration(&self, timer: &Element) -> Result<Option<TimerRegistration>> {
        let Some(config) = self.timer_config(timer)? else {
            return Ok(None);
        };
        let key = timer.key.clone();
        let owner = Rc::downgrade(&self.0);
        Ok(Some(self.timer_slot(&timer.key)?.register(
            config,
            move |tick| {
                let Some(owner) = owner.upgrade().map(Instance::from_state) else {
                    return false;
                };
                let Some(timer) = owner.definition().root.find_key(&key) else {
                    return false;
                };
                owner.handle_result(owner.trigger_timer(timer, tick))
            },
        )))
    }

    fn trigger_timer(&self, timer: &Element, tick: TimerTick) -> Result<bool> {
        self.timer_slot(&timer.key)?.try_deliver(
            &tick,
            || self.timer_config(timer),
            || {
                self.set_control_value(timer, "running", false.into())
                    .map(|_| ())
            },
            || {
                if let Some(frame) = tick.frame {
                    let event = if matches!(timer.visual, Visual::Builtin(ItemKind::GameClock)) {
                        "step"
                    } else {
                        "triggered"
                    };
                    self.handler(
                        timer,
                        event,
                        &[
                            frame.frame_time.into(),
                            frame.elapsed_time.into(),
                            frame.current_frame.into(),
                        ],
                    )
                    .map(|_| ())
                } else {
                    self.handler(timer, "triggered", &[]).map(|_| ())
                }
            },
        )
    }
}
