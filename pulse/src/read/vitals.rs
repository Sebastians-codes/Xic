//! What the kernel says of the machine's other parts: network, disks, graphics cards, the
//! temperature and the battery.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

/// Bytes since the start: received and sent, or read and written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    pub into: u64,
    pub out: u64,
}

/// What a graphics card does; whatever it does not tell is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Doing {
    /// In parts of a hundred.
    pub busy: Option<u8>,
    /// In thousandths of a degree.
    pub heat: Option<i32>,
    /// Bytes of its own memory.
    pub held: Option<u64>,
    /// What it takes, in thousandths of a watt, and whether the processor's is in it: some are
    /// one chip.
    pub power: Option<u32>,
    pub with_cpu: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card {
    pub maker: &'static str,
    /// `None` while it sleeps. It is not asked then: that would wake it.
    pub doing: Option<Doing>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Charge {
    #[default]
    Resting,
    Filling,
    Draining,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    /// In parts of a hundred.
    pub full: u8,
    pub charge: Charge,
    /// Until it is empty or full, as it goes now.
    pub left: Option<Duration>,
    /// What goes out of it or into it, in thousandths of a watt.
    pub power: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vitals {
    pub network: Flow,
    pub disk: Flow,
    /// The processor's, in thousandths of a degree.
    pub heat: Option<i32>,
    pub cards: Vec<Card>,
    pub battery: Option<Battery>,
}

fn text(path: &Path) -> Option<String> {
    let mut text = fs::read_to_string(path).ok()?;
    text.truncate(text.trim_end().len());
    Some(text)
}

fn number<T: std::str::FromStr>(path: &Path) -> Option<T> {
    text(path)?.parse().ok()
}

/// What is in a folder, in the order of the names: the kernel gives them in any.
fn inside(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> =
        fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    all.sort();
    all
}

fn name(path: &Path) -> &str {
    path.file_name().and_then(|name| name.to_str()).unwrap_or_default()
}

/// Reads all of it but what `teller` is needed for.
pub(super) fn read(proc: &Path, sys: &Path, teller: &mut Teller) -> Vitals {
    Vitals {
        network: network(&text(&proc.join("net/dev")).unwrap_or_default(), sys),
        disk: disk(&text(&proc.join("diskstats")).unwrap_or_default(), sys),
        heat: heat(sys),
        cards: cards(sys, teller),
        battery: battery(sys),
    }
}

/// Only what has a device behind it counts: a bridge or a tunnel carries the same bytes again.
fn network(table: &str, sys: &Path) -> Flow {
    let mut flow = Flow::default();
    for line in table.lines() {
        let Some((name, numbers)) = line.split_once(':') else { continue };
        if !sys.join("class/net").join(name.trim()).join("device").exists() {
            continue;
        }
        let numbers: Vec<u64> =
            numbers.split_ascii_whitespace().map(|n| n.parse().unwrap_or(0)).collect();
        flow.into += numbers.first().copied().unwrap_or(0);
        flow.out += numbers.get(8).copied().unwrap_or(0);
    }
    flow
}

/// Whole disks only: their parts, and disks made of others, would count twice.
fn disk(table: &str, sys: &Path) -> Flow {
    let mut flow = Flow::default();
    for line in table.lines() {
        let words: Vec<&str> = line.split_ascii_whitespace().collect();
        let Some(name) = words.get(2) else { continue };
        if !sys.join("block").join(name).join("device").exists() {
            continue;
        }
        // in sectors, which are 512 bytes here whatever the disk's own are
        let sectors = |at: usize| words.get(at).and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
        flow.into += sectors(5) * 512;
        flow.out += sectors(9) * 512;
    }
    flow
}

fn heat(sys: &Path) -> Option<i32> {
    let known = ["k10temp", "coretemp", "zenpower", "cpu_thermal"];
    let sensors = inside(&sys.join("class/hwmon"));
    let of_cpu = |sensor: &&PathBuf| {
        text(&sensor.join("name")).is_some_and(|name| known.contains(&name.as_str()))
    };
    number(&sensors.iter().find(of_cpu)?.join("temp1_input"))
}

fn cards(sys: &Path, teller: &mut Teller) -> Vec<Card> {
    let drm = inside(&sys.join("class/drm"));
    let is_card = |path: &&PathBuf| {
        let number = name(path).strip_prefix("card");
        number.is_some_and(|number| number.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut cards = Vec::new();
    let mut told = false;
    for card in drm.iter().filter(is_card) {
        let device = card.join("device");
        let maker = match text(&device.join("vendor")).as_deref() {
            Some("0x10de") => "NVIDIA",
            Some("0x1002") => "AMD",
            Some("0x8086") => "Intel",
            _ => continue,
        };
        let asleep = text(&device.join("power/runtime_status")).is_some_and(|s| s != "active");
        if asleep {
            cards.push(Card { maker, doing: None });
            continue;
        }
        let mut doing = Doing {
            busy: number(&device.join("gpu_busy_percent")),
            heat: inside(&device.join("hwmon"))
                .iter()
                .find_map(|sensor| number(&sensor.join("temp1_input"))),
            held: number(&device.join("mem_info_vram_used")),
            ..Doing::default()
        };
        if let Some(sensor) = inside(&device.join("hwmon")).first() {
            let of = |name: &str| number::<u64>(&sensor.join(name));
            let power = of("power1_average").or_else(|| of("power1_input"));
            doing.power = power.map(|power| (power / 1000) as u32);
            // the voltage of the rest of the chip, which only one with a processor has
            doing.with_cpu = text(&sensor.join("in1_label")).as_deref() == Some("vddnb");
        }
        if maker == "NVIDIA" {
            // Being asked keeps this one awake. So it is only while a screen hangs on it, for
            // which it has to be awake anyway.
            let outputs = drm.iter().filter(|output| {
                let output = name(output).strip_prefix(name(card));
                output.is_some_and(|rest| rest.starts_with('-'))
            });
            let mut states = outputs.filter_map(|output| text(&output.join("status")));
            if states.any(|state| state == "connected") {
                told = true;
                let at = fs::canonicalize(&device).unwrap_or_default();
                doing = teller.doing(name(&at)).unwrap_or(doing);
            }
        }
        cards.push(Card { maker, doing: Some(doing) });
    }
    if !told {
        teller.rest();
    }
    cards
}

/// The folder of the machine's own battery.
fn supply(sys: &Path) -> Option<PathBuf> {
    inside(&sys.join("class/power_supply")).into_iter().find(|supply| {
        // a mouse has one as well
        let of_device = text(&supply.join("scope")).as_deref() == Some("Device");
        text(&supply.join("type")).as_deref() == Some("Battery") && !of_device
    })
}

/// What does not change about a battery while one looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    /// The watt hours it has when it is full, and had when it was new.
    pub whole: f32,
    pub new: Option<f32>,
    /// How many times it was filled.
    pub cycles: Option<u32>,
}

pub fn cell(sys: &Path) -> Option<Cell> {
    let it = supply(sys)?;
    let of = |name: &str| number::<u64>(&it.join(name)).filter(|&number| number > 0);
    // told as energy by some, as charge by others
    let hours = |energy: &str, charge: &str| {
        let energy = of(energy).map(|energy| energy as f32 / 1e6);
        let volts = || of("voltage_min_design").or_else(|| of("voltage_now"));
        energy.or_else(|| Some(of(charge)? as f32 / 1e6 * (volts()? as f32 / 1e6)))
    };
    Some(Cell {
        whole: hours("energy_full", "charge_full")?,
        new: hours("energy_full_design", "charge_full_design"),
        cycles: of("cycle_count").map(|count| count as u32),
    })
}

fn battery(sys: &Path) -> Option<Battery> {
    let it = supply(sys)?;
    let of = |name: &str| number::<u64>(&it.join(name)).filter(|&number| number > 0);
    let charge = match text(&it.join("status")).as_deref() {
        Some("Charging") => Charge::Filling,
        Some("Discharging") => Charge::Draining,
        _ => Charge::Resting,
    };
    // told as energy and power by some, as charge and current by others
    let [now, whole, pace] = [
        of("energy_now").or_else(|| of("charge_now")),
        of("energy_full").or_else(|| of("charge_full")),
        of("power_now").or_else(|| of("current_now")),
    ];
    let way = match charge {
        Charge::Resting => None,
        Charge::Draining => now,
        Charge::Filling => whole.zip(now).map(|(whole, now)| whole.saturating_sub(now)),
    };
    let left = way.zip(pace).map(|(way, pace)| Duration::from_secs(way * 3600 / pace));
    let power = of("power_now").map(|power| power / 1000).or_else(|| {
        // a millionth of one times a millionth of the other
        Some(of("current_now")? * of("voltage_now")? / 1_000_000_000)
    });
    let power = power.filter(|_| charge != Charge::Resting).map(|power| power as u32);
    Some(Battery { full: number(&it.join("capacity"))?, charge, left, power })
}

/// The driver of NVIDIA's cards tells nothing in files; the tool that comes with it does, a line
/// every so often for as long as it runs.
#[derive(Default)]
pub(super) struct Teller {
    tool: Option<PathBuf>,
    /// Seconds between two of its lines.
    every: u64,
    running: Option<Child>,
    /// By where the card is, as `01:00.0`.
    said: Arc<Mutex<HashMap<String, Doing>>>,
}

impl Teller {
    pub fn new(tool: PathBuf, every: Duration) -> Self {
        let every = every.as_secs();
        Self { tool: Some(tool), every, running: None, said: Arc::default() }
    }

    /// What the card at this place on the bus does, `0000:01:00.0`. Nothing at first: the tool is
    /// only started then.
    fn doing(&mut self, at: &str) -> Option<Doing> {
        if self.running.is_none() {
            // where it is missing or fails, it is not tried again
            self.running = self.tool.take().and_then(|tool| self.start(tool).ok());
        }
        let (_, at) = at.split_once(':')?;
        self.said.lock().unwrap_or_else(PoisonError::into_inner).get(at).copied()
    }

    fn start(&self, tool: PathBuf) -> std::io::Result<Child> {
        let mut child = Command::new(tool)
            .arg("--query-gpu=pci.bus_id,utilization.gpu,temperature.gpu,memory.used,power.draw")
            .arg("--format=csv,noheader,nounits")
            .arg(format!("--loop={}", self.every.max(1)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        if let Some(lines) = child.stdout.take() {
            let said = self.said.clone();
            // it ends with the tool, whose next line finds nobody listening once we are gone
            std::thread::Builder::new().name("pulse-cards".into()).spawn(move || {
                for line in BufReader::new(lines).lines().map_while(Result::ok) {
                    if let Some((at, doing)) = told(&line) {
                        said.lock().unwrap_or_else(PoisonError::into_inner).insert(at, doing);
                    }
                }
                said.lock().unwrap_or_else(PoisonError::into_inner).clear();
            })?;
        }
        Ok(child)
    }

    /// Nobody may be asked now: the card is to be able to fall asleep.
    fn rest(&mut self) {
        if let Some(mut child) = self.running.take() {
            // it may have ended by itself
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Teller {
    fn drop(&mut self) {
        self.rest();
    }
}

/// `00000000:01:00.0, 39, 43.89, 880, 11.38`, in parts of a hundred, degrees, MiB and watts. What
/// it can't say it says in words.
fn told(line: &str) -> Option<(String, Doing)> {
    let words: Vec<&str> = line.split(',').map(str::trim).collect();
    let [at, busy, heat, held, power] = words[..] else { return None };
    let doing = Doing {
        busy: busy.parse().ok(),
        heat: heat.parse::<f32>().ok().map(|degrees| (degrees * 1000.0) as i32),
        held: held.parse::<u64>().ok().map(|mib| mib << 20),
        power: power.parse::<f32>().ok().map(|watts| (watts * 1000.0) as u32),
        with_cpu: false,
    };
    Some((at.split_once(':')?.1.to_ascii_lowercase(), doing))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::super::tests::Folder;
    use super::*;

    #[test]
    fn only_what_has_a_device_counts() {
        let folder = Folder::new("flows");
        let (net, disks) = (["enp2s0", "wlan0"], ["nvme0n1", "sda"]);
        net.iter().for_each(|name| folder.write(&format!("class/net/{name}/device/x"), ""));
        disks.iter().for_each(|name| folder.write(&format!("block/{name}/device/x"), ""));
        folder.write(
            "net/dev",
            "Inter-| Receive | Transmit\n face |bytes\n    lo: 9 1 0 0 0 0 0 0 9 1 0\n\
             enp2s0: 100 1 0 0 0 0 0 0 7 1 0\n wlan0:20 1 0 0 0 0 0 0 1 1 0\n\
             tun0: 5 1 0 0 0 0 0 0 5 0\n",
        );
        folder.write(
            "diskstats",
            "259 0 nvme0n1 5 0 10 3 5 0 4 9 0\n259 1 nvme0n1p1 5 0 10 3 5 0 4 9 0\n\
             8 0 sda 5 0 1 3 5 0 1 9 0\n252 0 zram0 5 0 99 3 5 0 99 9 0\nnonsense\n",
        );
        let vitals = read(&folder.0, &folder.0, &mut Teller::default());
        assert_eq!(vitals.network, Flow { into: 120, out: 8 });
        assert_eq!(vitals.disk, Flow { into: 11 * 512, out: 5 * 512 });
    }

    #[test]
    fn the_battery_says_how_long_it_lasts() {
        let folder = Folder::new("battery");
        folder.write("class/power_supply/AC/type", "Mains\n");
        folder.write("class/power_supply/A-mouse/type", "Battery\n");
        folder.write("class/power_supply/A-mouse/scope", "Device\n");
        let write = |name: &str, text: &str| {
            folder.write(&format!("class/power_supply/BAT1/{name}"), text);
        };
        let of = || battery(&folder.0);
        assert_eq!(of(), None, "a mouse's is not ours");
        write("type", "Battery\n");
        write("capacity", "95\n");
        write("status", "Not charging\n");
        write("power_now", "0\n");
        assert_eq!(of(), Some(Battery { full: 95, charge: Charge::Resting, ..Battery::default() }));
        write("status", "Discharging\n");
        write("energy_now", "50000000\n");
        write("energy_full", "80000000\n");
        write("power_now", "20000000\n");
        let hours = |hours: f32| Some(Duration::from_secs_f32(hours * 3600.0));
        assert_eq!(of().unwrap().left, hours(2.5));
        write("status", "Charging\n");
        assert_eq!(of().unwrap().left, hours(1.5));
    }

    /// A card of NVIDIA's, and a tool that writes down that it was started.
    fn nvidia(folder: &Folder, state: &str, output: &str) -> PathBuf {
        folder.write("devices/0000:01:00.0/vendor", "0x10de\n");
        folder.write("devices/0000:01:00.0/power/runtime_status", &format!("{state}\n"));
        folder.write("class/drm/card2-HDMI-A-1/status", &format!("{output}\n"));
        folder.write("class/drm/card2/x", "");
        let device = folder.0.join("class/drm/card2/device");
        let _ = fs::remove_file(&device);
        symlink(folder.0.join("devices/0000:01:00.0"), device).unwrap();
        let tool = folder.0.join("tool");
        let script = format!(
            "#!/bin/sh\n: > {}/asked\necho '00000000:01:00.0, 39, 43.5, 880, 11.38'\nexec sleep 20\n",
            folder.0.display()
        );
        fs::write(&tool, script).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        tool
    }

    #[test]
    fn a_card_is_never_kept_awake_by_asking_it() {
        for (state, output) in [("suspended", "connected"), ("active", "disconnected")] {
            let folder = Folder::new(&format!("asleep-{state}"));
            let mut teller = Teller::new(nvidia(&folder, state, output), Duration::ZERO);
            let doing = (state == "active").then(Doing::default);
            assert_eq!(cards(&folder.0, &mut teller), [Card { maker: "NVIDIA", doing }]);
            assert!(teller.running.is_none() && !folder.0.join("asked").exists());
        }
    }

    #[test]
    fn a_card_that_shows_a_screen_is_asked_until_it_shows_none() {
        let folder = Folder::new("awake");
        let mut teller = Teller::new(nvidia(&folder, "active", "connected"), Duration::ZERO);
        let want = Doing {
            busy: Some(39),
            heat: Some(43_500),
            held: Some(880 << 20),
            power: Some(11_380),
            with_cpu: false,
        };
        let limit = std::time::Instant::now() + Duration::from_secs(5);
        while cards(&folder.0, &mut teller)[0].doing != Some(want) {
            assert!(std::time::Instant::now() < limit, "the tool was never heard");
            std::thread::sleep(Duration::from_millis(5));
        }
        folder.write("class/drm/card2-HDMI-A-1/status", "disconnected\n");
        assert_eq!(cards(&folder.0, &mut teller)[0].doing, Some(Doing::default()));
        assert!(teller.running.is_none(), "the tool was ended");
    }

    #[test]
    fn what_a_card_tells_in_files_is_read() {
        let folder = Folder::new("amd");
        let write = |name: &str, text: &str| folder.write(&format!("class/drm/{name}"), text);
        write("card1/device/vendor", "0x1002\n");
        write("card1/device/gpu_busy_percent", "12\n");
        write("card1/device/mem_info_vram_used", "4096\n");
        write("card1/device/hwmon/hwmon9/temp1_input", "44000\n");
        write("card1/device/hwmon/hwmon9/power1_average", "24013000\n");
        write("card1/device/hwmon/hwmon9/in1_label", "vddnb\n");
        write("card1-DP-1/status", "disconnected\n");
        write("renderD128/device/vendor", "0x1002\n");
        folder.write("class/hwmon/hwmon1/name", "nvme\n");
        folder.write("class/hwmon/hwmon1/temp1_input", "30000\n");
        folder.write("class/hwmon/hwmon4/name", "k10temp\n");
        folder.write("class/hwmon/hwmon4/temp1_input", "52125\n");
        let vitals = read(&folder.0, &folder.0, &mut Teller::default());
        let doing = Doing {
            busy: Some(12),
            heat: Some(44_000),
            held: Some(4096),
            power: Some(24_013),
            with_cpu: true,
        };
        let doing = Some(doing);
        assert_eq!(vitals.cards, [Card { maker: "AMD", doing }]);
        assert_eq!(vitals.heat, Some(52_125));
    }

    #[test]
    fn words_in_place_of_a_number_are_nothing() {
        let (at, doing) = told("00000000:0A:00.0, [N/A], 44, [N/A], 11.50").unwrap();
        assert_eq!((&*at, doing.busy, doing.heat), ("0a:00.0", None, Some(44_000)));
        assert_eq!(doing.power, Some(11_500));
        assert_eq!(told("No devices were found"), None);
    }
}
