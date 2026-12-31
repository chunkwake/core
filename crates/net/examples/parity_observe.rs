//! Наблюдения для scripts/vanilla_parity.py. На входе только стимулы, без ответов.
use chunkwake_net::campfire::{Action, Campfire};
use chunkwake_net::items::{self, Dropped};
use chunkwake_net::mobs::{self, Mob, Senses, World, frog_variant_for_biome, frog_variant_name};
use chunkwake_net::{click, furnace};
use chunkwake_net::{fluids, mobs::Species, placement::Placement, redstone};
use chunkwake_protocol::inventory::Stack;
use chunkwake_worldgen::biome::BiomeSource;
use std::io::{self, BufRead};

fn mob_ticks(case: &str, mut mob: Mob, ticks: u32) {
    let world = World {
        shape: &|p| if p[1] < 64 { mobs::FULL } else { &[] },
        water: &|_| false,
        cell: None,
        info: None,
        surface: None,
        min_y: -64,
    };
    let mut senses = Senses {
        level: &mobs::PLAIN_LEVEL,
        untouchable: &[],
        crowd: &[],
        grudges: &[],
        players: &[],
        prey: &[],
        tempters: &[],
        kin: &[],
        items: &[],
        trusted_hurts: &[],
        rand: &mut || 0.75,
        sight: &|_, _| true,
        difficulty: 2,
        entity_id: 1,
        bright_outside: true,
        mob_griefing: false,
        jump_boost: None,
        nautilus_targets: &[],
        team: None,
    };
    mob.on_ground = true;
    for t in 1..=ticks {
        let removed = mobs::tick(&mut mob, &world, &mut senses) || mob.discard;
        print!("mob/{case}/{t} ");
        if mob.species == Species::Endermite {
            println!("{},{}", mob.endermite_life, removed);
        } else {
            println!("{},{},{},{}", mob.age, mob.is_baby(), mob.love, removed);
        }
        if removed {
            break;
        }
    }
}

fn pickup(limit: i32, slot: i32, cursor: i32, button: i8) -> (i32, i32) {
    let rules = click::Rules {
        max_stack: &|_| limit,
        mount_saddle: None,
        mount_armor: None,
        equip: &|_, _| None,
        smeltable: &|_| false,
        fuel: &|_| false,
        bucket: None,
        lapis: None,
        grindable: &|_| false,
        creative: false,
        can_take_output: true,
        smithing_accept: &|_, _| false,
        loom_accept: &|_, _| false,
        brewing_accept: &|_, _| false,
        cartography_accept: &|_, _| false,
        beacon_payment: &|_| false,
    };
    let kind = click::Kind::Chest(27);
    let mut slots = vec![None; kind.size()];
    slots[0] = (slot > 0).then(|| Stack::new(1, slot));
    let mut carried = (cursor > 0).then(|| Stack::new(1, cursor));
    let mut menu = click::Menu {
        kind,
        slots: &mut slots,
        carried: &mut carried,
        drag: &mut click::Drag::default(),
        rules: &rules,
        craft: &mut |_| unreachable!(),
        taken: Vec::new(),
    };
    assert!(menu.click(0, button, click::PICKUP).is_empty());
    (
        slots[0].map_or(0, |s| s.count),
        carried.map_or(0, |s| s.count),
    )
}

fn main() {
    let nether = BiomeSource::nether();
    let mut states = Vec::new();
    for line in io::stdin().lock().lines() {
        let line = line.expect("input");
        let fields: Vec<_> = line.split_whitespace().collect();
        match fields.as_slice() {
            ["attributes"] => {
                for species in Species::ALL {
                    let (width, height) = species.size();
                    println!(
                        "attributes/{} {width},{height},{},{},{}",
                        species.name(),
                        species.eye_height(),
                        species.max_health(),
                        species.speed()
                    );
                }
            }
            ["button", name] => println!("button/{name} {}", redstone::button_ticks(name)),
            ["plate", name, n] => println!(
                "plate/{name}/{n} {},{},{}",
                redstone::plate_ticks(name),
                redstone::plate_power(name, n.parse().unwrap()),
                redstone::living_only(name)
            ),
            ["pickup", case, limit, slot, cursor, button] => {
                let (a, b) = pickup(
                    limit.parse().unwrap(),
                    slot.parse().unwrap(),
                    cursor.parse().unwrap(),
                    button.parse().unwrap(),
                );
                println!("pickup/{case} {a},{b}");
            }
            [
                "merge",
                case,
                limit,
                a,
                b,
                ax,
                ay,
                az,
                age_a,
                bx,
                by,
                bz,
                age_b,
                other,
            ] => {
                let mut left = Dropped::new(
                    [0.; 3],
                    [0.; 3],
                    Stack::new(1, a.parse().unwrap()),
                    items::BLOCK_DELAY,
                );
                left.pos = [ax, ay, az].map(|s| s.parse().unwrap());
                left.age = age_a.parse().unwrap();
                let mut right = Dropped::new(
                    [bx, by, bz].map(|s| s.parse().unwrap()),
                    [0.; 3],
                    Stack::new(other.parse().unwrap(), b.parse().unwrap()),
                    items::BLOCK_DELAY,
                );
                right.age = age_b.parse().unwrap();
                println!(
                    "merge/{case} {}",
                    items::can_merge(&left, &right, limit.parse().unwrap())
                );
            }
            ["motion", case, vx, vy, vz, age, duration] => {
                let mut item = Dropped::new(
                    [0., 80., 0.],
                    [vx, vy, vz].map(|s| s.parse().unwrap()),
                    Stack::new(1, 1),
                    items::BLOCK_DELAY,
                );
                item.age = age.parse().unwrap();
                for tick in 1..=duration.parse::<u32>().unwrap() {
                    items::step(&mut item, |_| false);
                    let [x, y, z] = item.pos;
                    let [u, v, w] = item.vel;
                    println!(
                        "motion/{case}/{tick} {x},{y},{z},{u},{v},{w},{},{}",
                        item.age,
                        item.expired()
                    );
                    if item.expired() {
                        break;
                    }
                }
            }
            ["cook", case, duration, count, filled, limit] => {
                let time = duration.parse().unwrap();
                let filled = filled.parse().unwrap();
                let env = furnace::Env {
                    hooks: None,
                    recipe: &|s| {
                        (s.item == 1).then(|| furnace::Cook {
                            result: Stack::new(2, count.parse().unwrap()),
                            time,
                            recipe: 1,
                            experience: 0.0,
                        })
                    },
                    fuel: &|_| Some((1600, 1.0)),
                    max_stack: &|_| limit.parse().unwrap(),
                    remainder: &|_| None,
                    sponge: None,
                };
                let mut oven = furnace::Furnace::new(0);
                oven.set_slots(
                    [
                        Some(Stack::new(1, 1)),
                        Some(Stack::new(3, 1)),
                        (filled > 0).then(|| Stack::new(2, filled)),
                    ],
                    &env,
                );
                for tick in 1..=time + 1 {
                    oven.tick(&env);
                    if tick == 1 || tick >= time - 1 {
                        let [a, b, c] = oven.slots.map(|s| s.map_or(0, |s| s.count));
                        println!("cook/{case}/{tick} {a},{b},{c},{}", oven.cook);
                    }
                }
            }
            ["cow", case, age, locked, love, ticks] => {
                let mut cow = Mob::new(Species::Cow, [0.5, 64., 0.5], 1);
                cow.age = age.parse().unwrap();
                cow.age_locked = *locked == "1";
                cow.love = love.parse().unwrap();
                mob_ticks(case, cow, ticks.parse().unwrap());
            }
            ["endermite", case, life, persistent, ticks] => {
                let mut mite = Mob::new(Species::Endermite, [0.5, 64., 0.5], 1);
                mite.endermite_life = life.parse().unwrap();
                mite.persistent = *persistent == "1";
                mob_ticks(case, mite, ticks.parse().unwrap());
            }
            ["frog", biome, cold, warm] => {
                let variant = frog_variant_for_biome(*cold == "1", *warm == "1");
                println!("frog/{biome} {}", frog_variant_name(variant));
            }
            ["air", case, vx, vy, vz] => {
                let stack = Stack {
                    item: 1,
                    count: 1,
                    damage: 0,
                    extra: 0,
                };
                let velocity = [vx, vy, vz].map(|v| v.parse().unwrap());
                let mut item = Dropped::new([0., 80., 0.], velocity, stack, items::BLOCK_DELAY);
                for tick in 1..=20 {
                    items::step(&mut item, |_| false);
                    if matches!(tick, 1 | 5 | 20) {
                        let [x, y, z] = item.pos;
                        let [u, v, w] = item.vel;
                        println!("air/{case}/{tick} {x},{y},{z},{u},{v},{w}");
                    }
                }
            }
            ["campfire", ticks] => {
                let mut fire = Campfire::new();
                let raw = Stack {
                    item: 1,
                    count: 1,
                    damage: 0,
                    extra: 0,
                };
                assert!(fire.place(raw, ticks.parse().unwrap()));
                for tick in 1..=10000 {
                    fire.begin_tick();
                    if let Action::Ready { .. } = fire.next_lit(|_| Some(Stack::new(2, 1))) {
                        println!("campfire/{ticks} {tick}");
                        break;
                    }
                }
            }
            ["item", item] => {
                for mob in Species::ALL {
                    if mob.is_food(item) {
                        println!("food/{} {item}", mob.name());
                    }
                    if mob.is_tempted(item) {
                        println!("tempt/{} {item}", mob.name());
                    }
                }
            }
            ["block", name] => {
                if redstone::is_button(name) {
                    println!("redstone/buttons {name}");
                }
                if redstone::is_plate(name) {
                    println!("redstone/pressure_plates {name}");
                }
            }
            ["state", name, props @ ..] => {
                let props = props
                    .iter()
                    .map(|p| {
                        let (k, v) = p.split_once('=').expect("property");
                        (k.to_string(), v.to_string())
                    })
                    .collect();
                states.push(Some((name.to_string(), props)));
            }
            ["nether", t, h, w] => {
                let point = [
                    t.parse().unwrap(),
                    h.parse().unwrap(),
                    0,
                    0,
                    0,
                    w.parse().unwrap(),
                ];
                println!("nether/{t},{h},{w} {}", nether.name(&point).expect("biome"));
            }
            _ => panic!("unknown input: {line}"),
        }
    }
    for mob in Species::ALL {
        println!("species {}", mob.name());
        if mob.is_raider() {
            println!("raiders {}", mob.name());
        }
    }
    let count = states.len();
    let placement = Placement::new(states, vec![0; count], Default::default());
    for id in 0..count as u32 {
        let kind = fluids::state_fluid(&placement, id).map_or("empty", |f| f.kind.block());
        println!("fluid/{id} {kind}");
    }
}
