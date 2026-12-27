package dev.chunkwake.bridge;

import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import net.minecraft.commands.arguments.blocks.BlockStateParser;
import net.minecraft.world.level.block.state.BlockState;
import org.bukkit.Color;
import org.bukkit.Particle;
import org.bukkit.block.data.BlockData;
import org.bukkit.craftbukkit.block.data.CraftBlockData;
import org.bukkit.inventory.ItemStack;

/**
 * Общий путь {@code World.spawnParticle}/{@code Player.spawnParticle} в Rust:
 * ключ {@link Particle}, позиция, разброс, скорость и необязательное тело
 * сложной частицы (hex-строка байтов сетевого кодека).
 */
final class ParticleWire {
    /** Частицы, которым нужны данные; без тела такой пакет клиент не разберёт. */
    private static final Set<String> NEEDS_DATA = Set.of(
            "dust",
            "dust_color_transition",
            "block",
            "block_crumble",
            "block_marker",
            "dust_pillar",
            "falling_dust",
            "dragon_breath",
            "effect",
            "entity_effect",
            "instant_effect",
            "flash",
            "item",
            "item_cobweb",
            "sculk_charge",
            "shriek",
            "tinted_leaves",
            "trail",
            "vibration",
            "geyser",
            "geyser_base",
            "geyser_plume",
            "geyser_poof");

    private static final Set<String> WARNED = ConcurrentHashMap.newKeySet();

    private ParticleWire() {
    }

    /** Команда для Rust; {@code null} — частицу/данные мост пока не умеет. */
    static String command(Particle particle, double x, double y, double z, int count,
            double offsetX, double offsetY, double offsetZ,
            double speedX, double speedY, double speedZ,
            Particle.RandomizationType randomization, Object data, boolean force) {
        if (particle == null || count < 0
                || !Double.isFinite(x) || !Double.isFinite(y) || !Double.isFinite(z)
                || !Double.isFinite(offsetX) || !Double.isFinite(offsetY)
                || !Double.isFinite(offsetZ) || !Double.isFinite(speedX)
                || !Double.isFinite(speedY) || !Double.isFinite(speedZ)) {
            return null;
        }
        String body = body(particle, data);
        if (body == null) {
            return null;
        }
        int random = randomization == null ? 0 : randomization.ordinal();
        StringBuilder out = new StringBuilder("particle ");
        out.append(particle.getKey()).append(' ')
                .append(x).append(' ').append(y).append(' ').append(z).append(' ')
                .append(count).append(' ')
                .append(offsetX).append(' ').append(offsetY).append(' ').append(offsetZ).append(' ')
                .append(speedX).append(' ').append(speedY).append(' ').append(speedZ).append(' ')
                .append(random).append(force ? " 1" : " 0");
        if (!body.isEmpty()) {
            out.append(' ').append(body);
        }
        return out.toString();
    }

    /** Тело частицы в hex; пустая строка — тело не нужно; {@code null} — не поддержано. */
    static String body(Particle particle, Object data) {
        if (data == null) {
            String path = particle.getKey().getKey();
            // С 26.4 у пузырей и нисходящего потока есть число; в API 26.3 его
            // нет, поэтому шлём ванильное значение по умолчанию.
            if (path.equals("bubble_column_up") || path.equals("current_down")) {
                return hex(ByteBuffer.allocate(4).putFloat(0.5f).array());
            }
            if (NEEDS_DATA.contains(path)) {
                unsupported(particle, "null data");
                return null;
            }
            return "";
        }
        if (data instanceof Particle.DustTransition transition) {
            ByteBuffer body = ByteBuffer.allocate(12);
            body.putInt(transition.getColor().asARGB());
            body.putInt(transition.getToColor().asARGB());
            body.putFloat(transition.getSize());
            return hex(body.array());
        }
        if (data instanceof Particle.DustOptions dust) {
            ByteBuffer body = ByteBuffer.allocate(8);
            body.putInt(dust.getColor().asARGB());
            body.putFloat(dust.getSize());
            return hex(body.array());
        }
        if (data instanceof BlockData block) {
            byte[] state = blockState(block);
            if (state == null) {
                unsupported(particle, "unknown block state");
                return null;
            }
            return hex(state);
        }
        if (data instanceof Color color) {
            return hex(ByteBuffer.allocate(4).putInt(color.asRGB()).array());
        }
        if (data instanceof Float value) {
            return hex(ByteBuffer.allocate(4).putFloat(value).array());
        }
        if (data instanceof Integer value) {
            return hex(varInt(value));
        }
        if (data instanceof org.bukkit.Vibration vibration) {
            var destination = vibration.getDestination();
            ByteBuffer body = ByteBuffer.allocate(32);
            if (destination instanceof org.bukkit.Vibration.Destination.BlockDestination block) {
                var at = block.getLocation();
                if (at == null) {
                    unsupported(particle, "vibration block without location");
                    return null;
                }
                body.put(varInt(0));
                body.putLong(packedBlockPos(
                        at.getBlockX(), at.getBlockY(), at.getBlockZ()));
            } else if (destination
                    instanceof org.bukkit.Vibration.Destination.EntityDestination entity) {
                var target = entity.getEntity();
                if (target == null) {
                    unsupported(particle, "vibration entity without entity");
                    return null;
                }
                body.put(varInt(1));
                body.put(varInt(target.getEntityId()));
                body.putFloat(0.0F);
            } else {
                unsupported(particle, "unknown vibration destination");
                return null;
            }
            body.put(varInt(vibration.getArrivalTime()));
            return hex(Arrays.copyOf(body.array(), body.position()));
        }
        if (data instanceof Particle.Trail trail) {
            org.bukkit.Location target = trail.getTarget();
            if (target == null) {
                unsupported(particle, "trail without target");
                return null;
            }
            ByteBuffer head = ByteBuffer.allocate(28);
            head.putDouble(target.getX()).putDouble(target.getY()).putDouble(target.getZ());
            head.putInt(trail.getColor().asARGB());
            return hex(concat(head.array(), varInt(trail.getDuration())));
        }
        if (data instanceof Particle.Spell spell) {
            ByteBuffer body = ByteBuffer.allocate(8);
            body.putInt(spell.getColor().asARGB());
            body.putFloat(spell.getPower());
            return hex(body.array());
        }
        if (data instanceof Particle.GeyserBase geyser) {
            return hex(concat(varInt(geyser.getWaterBlocks()),
                    ByteBuffer.allocate(4).putFloat(geyser.getBurstImpulse()).array()));
        }
        if (data instanceof Particle.Geyser geyser) {
            return hex(varInt(geyser.getWaterBlocks()));
        }
        if (data instanceof ItemStack stack) {
            // `ItemParticleOption` несёт `ItemStackTemplate`: Rust кодирует
            // id предмета, количество и патч компонентов по строке StackImpl.
            String line = StackImpl.line(stack);
            if (line == null) {
                unsupported(particle, "empty ItemStack data");
                return null;
            }
            String body = Registries.world("itembody " + line);
            if (body.isEmpty()) {
                unsupported(particle, "unknown ItemStack data");
                return null;
            }
            return body;
        }
        unsupported(particle, data.getClass().getSimpleName());
        return null;
    }

    /** `BlockParticleOption`: VarInt сетевого id состояния блока. */
    private static byte[] blockState(BlockData data) {
        BlockState state = null;
        try {
            BlockStateParser.BlockResult parsed =
                    BlockStateParser.parseForBlock(null, data.getAsString(), false);
            if (parsed != null) {
                state = parsed.blockState;
            }
        } catch (Throwable ignored) {
            // Ниже пробуем NMS-состояние самого BlockData.
        }
        if (state == null) {
            state = CraftBlockData.getState(data);
        }
        if (state == null || state.id() < 0) {
            return null;
        }
        return varInt(state.id());
    }

    private static void unsupported(Particle particle, String data) {
        String name = particle.getKey().toString();
        if (WARNED.add(name + '/' + data)) {
            Bridge.log(2, "spawnParticle: " + name + " data=" + data
                    + " не поддержано мостом; пакет не отправлен");
        }
    }

    private static byte[] varInt(int value) {
        byte[] out = new byte[5];
        int length = 0;
        while ((value & ~0x7F) != 0) {
            out[length++] = (byte) ((value & 0x7F) | 0x80);
            value >>>= 7;
        }
        out[length++] = (byte) value;
        return Arrays.copyOf(out, length);
    }

    /** `BlockPos.asLong`: X 26 бит, Y 12, Z 26. */
    private static long packedBlockPos(int x, int y, int z) {
        return ((long) (x & 0x3FFFFFF) << 38)
                | (y & 0xFFF)
                | ((long) (z & 0x3FFFFFF) << 12);
    }

    private static byte[] concat(byte[] a, byte[] b) {
        byte[] out = Arrays.copyOf(a, a.length + b.length);
        System.arraycopy(b, 0, out, a.length, b.length);
        return out;
    }

    private static String hex(byte[] bytes) {
        char[] out = new char[bytes.length * 2];
        final char[] digits = "0123456789abcdef".toCharArray();
        for (int i = 0; i < bytes.length; i++) {
            int value = bytes[i] & 0xFF;
            out[i * 2] = digits[value >>> 4];
            out[i * 2 + 1] = digits[value & 0x0F];
        }
        return new String(out);
    }
}
