//! Creates a virtual mouse or touchpad and clicks with it.
//! WARNING: this moves and clicks the real pointer. Run it only while
//! test-target covers the screen.
//!
//! Usage: virtual-input mouse|touchpad [clicks]   (default 20)

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode as Abs, AttributeSet, EventType, InputEvent, KeyCode, PropType,
    RelativeAxisCode as Rel, UinputAbsSetup,
};
use spike_common::{Csv, now_ns, run_dir};
use std::thread::sleep;
use std::time::Duration;

const MS: Duration = Duration::from_millis(1);

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let kind = args.next().unwrap_or_default();
    let n: u32 = args.next().map_or(Ok(20), |s| s.parse())?;
    let dir = run_dir()?;
    let mut csv = Csv::create(&dir, &format!("virtual_{kind}.csv"), "click,sent_ns")?;
    match kind.as_str() {
        "mouse" => mouse(n, &mut csv)?,
        "touchpad" => touchpad(n, &mut csv)?,
        _ => anyhow::bail!("usage: virtual-input mouse|touchpad [clicks]"),
    }
    csv.flush()?;
    println!("sent {n} {kind} clicks");
    Ok(())
}

fn ev(t: EventType, code: u16, value: i32) -> InputEvent {
    InputEvent::new(t.0, code, value)
}

fn mouse(n: u32, csv: &mut Csv) -> anyhow::Result<()> {
    let keys = AttributeSet::from_iter([KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT, KeyCode::BTN_MIDDLE]);
    let axes = AttributeSet::from_iter([Rel::REL_X, Rel::REL_Y, Rel::REL_WHEEL]);
    let mut dev = VirtualDevice::builder()?
        .name("Swoomo virtual mouse")
        .with_keys(&keys)?
        .with_relative_axes(&axes)?
        .build()?;
    sleep(2000 * MS); // let the compositor and readers find the device
    let btn = KeyCode::BTN_LEFT.code();
    for i in 0..n {
        let dir = if i / 5 % 2 == 0 { 1 } else { -1 };
        for _ in 0..25 {
            dev.emit(&[
                ev(EventType::RELATIVE, Rel::REL_X.0, 4 * dir),
                ev(EventType::RELATIVE, Rel::REL_Y.0, if i % 2 == 0 { 2 } else { -2 }),
            ])?;
            sleep(8 * MS);
        }
        // An uneven pause keeps clicks from locking to the refresh rate.
        sleep((300 + i * 7 % 17) * MS);
        csv.row(format_args!("{},{}", i + 1, now_ns()))?;
        dev.emit(&[ev(EventType::KEY, btn, 1)])?;
        sleep(60 * MS);
        dev.emit(&[ev(EventType::KEY, btn, 0)])?;
        sleep(250 * MS);
    }
    Ok(())
}

fn touchpad(n: u32, csv: &mut Csv) -> anyhow::Result<()> {
    let keys = AttributeSet::from_iter([
        KeyCode::BTN_LEFT, KeyCode::BTN_TOUCH, KeyCode::BTN_TOOL_FINGER, KeyCode::BTN_TOOL_DOUBLETAP,
    ]);
    let props = AttributeSet::from_iter([PropType::POINTER, PropType::BUTTONPAD]);
    // 100 x 60 mm at 40 units per mm.
    let (x, y) = (AbsInfo::new(0, 0, 4000, 0, 0, 40), AbsInfo::new(0, 0, 2400, 0, 0, 40));
    let mut dev = VirtualDevice::builder()?
        .name("Swoomo virtual touchpad")
        .with_keys(&keys)?
        .with_properties(&props)?
        .with_absolute_axis(&UinputAbsSetup::new(Abs::ABS_X, x))?
        .with_absolute_axis(&UinputAbsSetup::new(Abs::ABS_Y, y))?
        .with_absolute_axis(&UinputAbsSetup::new(Abs::ABS_MT_SLOT, AbsInfo::new(0, 0, 4, 0, 0, 0)))?
        .with_absolute_axis(&UinputAbsSetup::new(Abs::ABS_MT_TRACKING_ID, AbsInfo::new(0, 0, 65535, 0, 0, 0)))?
        .with_absolute_axis(&UinputAbsSetup::new(Abs::ABS_MT_POSITION_X, x))?
        .with_absolute_axis(&UinputAbsSetup::new(Abs::ABS_MT_POSITION_Y, y))?
        .build()?;
    sleep(2000 * MS);
    for i in 0..n {
        let (px, py) = (1800 + (i as i32 % 5) * 60, 1200);
        csv.row(format_args!("{},{}", i + 1, now_ns()))?;
        dev.emit(&[
            ev(EventType::ABSOLUTE, Abs::ABS_MT_SLOT.0, 0),
            ev(EventType::ABSOLUTE, Abs::ABS_MT_TRACKING_ID.0, i as i32 + 1),
            ev(EventType::ABSOLUTE, Abs::ABS_MT_POSITION_X.0, px),
            ev(EventType::ABSOLUTE, Abs::ABS_MT_POSITION_Y.0, py),
            ev(EventType::KEY, KeyCode::BTN_TOUCH.code(), 1),
            ev(EventType::KEY, KeyCode::BTN_TOOL_FINGER.code(), 1),
            ev(EventType::ABSOLUTE, Abs::ABS_X.0, px),
            ev(EventType::ABSOLUTE, Abs::ABS_Y.0, py),
        ])?;
        sleep(50 * MS);
        dev.emit(&[
            ev(EventType::ABSOLUTE, Abs::ABS_MT_TRACKING_ID.0, -1),
            ev(EventType::KEY, KeyCode::BTN_TOUCH.code(), 0),
            ev(EventType::KEY, KeyCode::BTN_TOOL_FINGER.code(), 0),
        ])?;
        // Longer than libinput's tap-and-drag wait, so taps stay separate.
        sleep((700 + i * 7 % 17) * MS);
    }
    Ok(())
}
