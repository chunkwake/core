package dev.chunkwake.bridge;

import java.nio.charset.StandardCharsets;
import java.util.Arrays;
import java.util.HashMap;
import java.util.Map;
import java.util.Set;
import org.objectweb.asm.AnnotationVisitor;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.FieldVisitor;
import org.objectweb.asm.Handle;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;

/**
 * Поправка кода плагинов, собранных под прежние версии API (в Paper —
 * {@code Commodore}): переименованные константы, типы, ставшие интерфейсами
 * ({@code InventoryView}, {@code Sound}, {@code Attribute}), сменившие место
 * классы и методы с другой сигнатурой. Класс, который ничего такого не
 * упоминает, проверяется по таблице констант и отдаётся как есть.
 */
final class LegacyCode {
    /** Были классами или перечислениями, стали интерфейсами. */
    private static final Set<String> INTERFACES = Set.of(
            "org/bukkit/inventory/InventoryView", "org/bukkit/entity/Villager$Type",
            "org/bukkit/entity/Villager$Profession", "org/bukkit/entity/Frog$Variant",
            "org/bukkit/entity/Cat$Type", "org/bukkit/map/MapCursor$Type",
            "org/bukkit/block/banner/PatternType", "org/bukkit/Art", "org/bukkit/attribute/Attribute",
            "org/bukkit/block/Biome", "org/bukkit/Fluid", "org/bukkit/Sound");

    private static final Map<String, String> MOVED = Map.of(
            "org/bukkit/entity/TextDisplay$TextAligment", "org/bukkit/entity/TextDisplay$TextAlignment",
            "org/spigotmc/event/entity/EntityMountEvent", "org/bukkit/event/entity/EntityMountEvent",
            "org/spigotmc/event/entity/EntityDismountEvent", "org/bukkit/event/entity/EntityDismountEvent",
            "org/bukkit/block/data/type/Crafter$Orientation", "org/bukkit/block/Orientation",
            "org/bukkit/block/data/type/Jigsaw$Orientation", "org/bukkit/block/Orientation",
            "org/bukkit/block/data/type/MossyCarpet$Height", "org/bukkit/block/data/type/Wall$Height",
            "org/bukkit/block/data/type/PinkPetals", "org/bukkit/block/data/type/FlowerBed",
            "org/bukkit/block/data/type/PointedDripstone", "org/bukkit/block/data/type/Speleothem",
            "org/bukkit/block/data/type/PointedDripstone$Thickness",
            "org/bukkit/block/data/type/Speleothem$Thickness");

    /** Прочие владельцы, у которых есть что поправить. */
    private static final Set<String> OTHERS = Set.of("org/bukkit/Material", "org/bukkit/map/MapView",
            "org/bukkit/util/Consumer", "org/bukkit/OfflinePlayer", "org/bukkit/entity/Player",
            "org/bukkit/WorldCreator", "org/bukkit/event/entity/EntityCombustEvent", "org/bukkit/Bukkit",
            "org/bukkit/Server");

    private static final Set<String> VALUE_OF = Set.of("org/bukkit/block/banner/PatternType",
            "org/bukkit/block/Biome", "org/bukkit/entity/EntityType", "org/bukkit/potion/PotionType",
            "org/bukkit/Particle", "org/bukkit/loot/LootTables", "org/bukkit/attribute/Attribute",
            "org/bukkit/map/MapCursor$Type", "org/bukkit/inventory/ItemFlag", "org/bukkit/Sound");

    private static final int COW = LegacyNames.version("1.21.5");
    private static final int CUBE = LegacyNames.version("26.2");
    private static final String NAMES = "dev/chunkwake/bridge/LegacyNames";
    private static final byte[] BUKKIT = "org/bukkit/".getBytes(StandardCharsets.US_ASCII);
    private static final byte[] SPIGOT = "org/spigotmc/".getBytes(StandardCharsets.US_ASCII);
    private static final byte[] MYSQL = "com.mysql.jdbc.Driver".getBytes(StandardCharsets.US_ASCII);

    private final int version;
    private final boolean modern;
    private final Map<String, String> renames;

    LegacyCode(String apiVersion) {
        this.version = LegacyNames.version(apiVersion);
        this.modern = version >= LegacyNames.FLATTENING;
        Map<String, String> moved = new HashMap<>(MOVED);
        if (version < COW) {
            moved.put("org/bukkit/entity/Cow", "org/bukkit/entity/AbstractCow");
        }
        if (version < CUBE) {
            moved.put("org/bukkit/entity/Slime", "org/bukkit/entity/AbstractCubeMob");
        }
        this.renames = Map.copyOf(moved);
    }

    /** Код класса, пригодный для нынешнего API; тот же массив, если менять нечего. */
    byte[] adapt(byte[] code) {
        if (!contains(code, BUKKIT) && !contains(code, SPIGOT) && !contains(code, MYSQL)) {
            return code;
        }
        ClassReader reader = new ClassReader(code);
        if (!concerned(reader)) {
            return code;
        }
        byte[] moved = moved(code);
        reader = moved == code ? reader : new ClassReader(moved);
        ClassWriter writer = new ClassWriter(reader, 0);
        reader.accept(new Fix(writer), 0);
        return writer.toByteArray();
    }

    /**
     * Переехавшие типы. Имена типов в классе встречаются только строками
     * таблицы констант (сами по себе и внутри сигнатур), поэтому хватает
     * переписать её, не разбирая остальное.
     */
    private byte[] moved(byte[] code) {
        var in = java.nio.ByteBuffer.wrap(code);
        var out = new java.io.ByteArrayOutputStream(code.length + 64);
        int count = in.getShort(8) & 0xFFFF;
        out.write(code, 0, 10);
        boolean changed = false;
        int at = 10;
        for (int i = 1; i < count; i++) {
            int tag = code[at];
            int size = switch (tag) {
                case 1 -> 3 + (in.getShort(at + 1) & 0xFFFF);
                case 3, 4, 9, 10, 11, 12, 17, 18 -> 5;
                case 5, 6 -> 9;
                case 15 -> 4;
                default -> 3;
            };
            byte[] text = tag == 1 ? renamed(code, at + 3, size - 3) : null;
            if (text == null) {
                out.write(code, at, size);
            } else {
                changed = true;
                out.write(1);
                out.write(text.length >> 8);
                out.write(text.length);
                out.write(text, 0, text.length);
            }
            if (tag == 5 || tag == 6) {
                i++;
            }
            at += size;
        }
        if (!changed) {
            return code;
        }
        out.write(code, at, code.length - at);
        return out.toByteArray();
    }

    /** Строка с новыми именами типов или {@code null}, если старых в ней нет. */
    private byte[] renamed(byte[] code, int from, int length) {
        if (length < 20) {
            return null;
        }
        String text = new String(code, from, length, StandardCharsets.ISO_8859_1);
        if (!text.contains("org/bukkit/") && !text.contains("org/spigotmc/")) {
            return null;
        }
        String whole = renames.get(text);
        if (whole != null) {
            return whole.getBytes(StandardCharsets.ISO_8859_1);
        }
        StringBuilder out = null;
        int done = 0;
        for (int i = text.indexOf("Lorg/"); i >= 0; i = text.indexOf("Lorg/", i + 1)) {
            int end = i + 1;
            while (end < text.length() && ";<".indexOf(text.charAt(end)) < 0) {
                end++;
            }
            String to = end == text.length() ? null : renames.get(text.substring(i + 1, end));
            if (to != null) {
                out = out == null ? new StringBuilder() : out;
                out.append(text, done, i + 1).append(to);
                done = end;
            }
        }
        return out == null ? null
                : out.append(text, done, text.length()).toString().getBytes(StandardCharsets.ISO_8859_1);
    }

    private static boolean contains(byte[] code, byte[] what) {
        outer:
        for (int i = 0, end = code.length - what.length; i <= end; i++) {
            if (code[i] != what[0]) {
                continue;
            }
            for (int k = 1; k < what.length; k++) {
                if (code[i + k] != what[k]) {
                    continue outer;
                }
            }
            return true;
        }
        return false;
    }

    /** Упоминает ли таблица констант что-нибудь из поправляемого. */
    private boolean concerned(ClassReader reader) {
        char[] buffer = new char[reader.getMaxStringLength()];
        for (int i = 1; i < reader.getItemCount(); i++) {
            int at = reader.getItem(i);
            if (at == 0) {
                continue;
            }
            int tag = reader.readByte(at - 1);
            if (tag == 7) {
                String name = reader.readUTF8(at, buffer);
                if (affects(name)) {
                    return true;
                }
            } else if (tag == 12) {
                // Тип может встретиться только в сигнатуре метода или поля.
                String descriptor = reader.readUTF8(at + 2, buffer);
                if (mentions(descriptor)) {
                    return true;
                }
            } else if (tag == 8 && reader.readUTF8(at, buffer).equals("com.mysql.jdbc.Driver")) {
                return true;
            }
        }
        return false;
    }

    private boolean affects(String name) {
        return INTERFACES.contains(name) || renames.containsKey(name) || OTHERS.contains(name)
                || LegacyNames.knows(name);
    }

    private boolean mentions(String descriptor) {
        for (int from = descriptor.indexOf("Lorg/"); from >= 0; from = descriptor.indexOf("Lorg/", from + 1)) {
            int end = descriptor.indexOf(';', from);
            if (end < 0) {
                return false;
            }
            String name = descriptor.substring(from + 1, end);
            if (renames.containsKey(name) || name.equals("org/bukkit/util/Consumer")) {
                return true;
            }
        }
        return false;
    }

    private String constant(String owner, String name) {
        if (!modern && owner.equals("org/bukkit/Material")) {
            return name.startsWith("LEGACY_") ? name : "LEGACY_" + name;
        }
        return LegacyNames.rename(version, owner, name);
    }

    /** Вызов после поправки. */
    private record Call(int opcode, String owner, String name, String descriptor, boolean itf) {
        static Call to(String name, String descriptor) {
            return new Call(Opcodes.INVOKESTATIC, NAMES, name, descriptor, false);
        }
    }

    private Call call(Call c) {
        String owner = c.owner;
        String simple = owner.substring(owner.lastIndexOf('/') + 1);
        boolean fixed = c.opcode == Opcodes.INVOKESTATIC;
        if (fixed && c.name.equals("valueOf") && VALUE_OF.contains(owner)
                && c.descriptor.startsWith("(Ljava/lang/String;)")) {
            return Call.to("valueOf_" + simple, c.descriptor);
        }
        if (fixed && c.descriptor.startsWith("(Ljava/lang/String;)")
                && (c.name.equals("getByName") && (owner.equals("org/bukkit/enchantments/Enchantment")
                        || owner.equals("org/bukkit/potion/PotionEffectType"))
                || c.name.equals("fromName") && owner.equals("org/bukkit/entity/EntityType"))) {
            return Call.to(c.name + "_" + simple, c.descriptor);
        }
        if (owner.equals("org/bukkit/Material")) {
            return material(c);
        }
        if (INTERFACES.contains(owner)) {
            return new Call(c.opcode == Opcodes.INVOKEVIRTUAL ? Opcodes.INVOKEINTERFACE : c.opcode,
                    owner, c.name, c.descriptor, true);
        }
        if (owner.equals("org/bukkit/map/MapView") && c.name.equals("getId") && c.descriptor.equals("()S")) {
            return Call.to("getId_MapView", "(Lorg/bukkit/map/MapView;)S");
        }
        if (c.name.equals("getMap") && c.descriptor.equals("(S)Lorg/bukkit/map/MapView;")) {
            return new Call(c.opcode, owner, c.name, "(I)Lorg/bukkit/map/MapView;", c.itf);
        }
        if (c.name.equals("getDuration") && c.descriptor.equals("()I")
                && owner.startsWith("org/bukkit/event/entity/EntityCombust")) {
            return Call.to("getDuration_EntityCombustEvent", "(Lorg/bukkit/event/entity/EntityCombustEvent;)I");
        }
        if (c.name.equals("getPlayerProfile") && c.descriptor.equals("()Lorg/bukkit/profile/PlayerProfile;")
                && (owner.equals("org/bukkit/OfflinePlayer") || owner.equals("org/bukkit/entity/Player"))) {
            return new Call(c.opcode, owner, c.name, "()Lcom/destroystokyo/paper/profile/PlayerProfile;", c.itf);
        }
        if (owner.startsWith("org/bukkit") && c.descriptor.contains("Lorg/bukkit/util/Consumer;")) {
            return new Call(c.opcode, owner, c.name,
                    c.descriptor.replace("org/bukkit/util/Consumer", "java/util/function/Consumer"), c.itf);
        }
        return c;
    }

    private Call material(Call c) {
        String self = "(Lorg/bukkit/Material;)";
        switch (c.name) {
            case "values":
                return Call.to(modern ? "values_Material" : "legacyValues_Material", c.descriptor);
            case "ordinal":
                return modern ? Call.to("ordinal_Material", self + "I") : c;
            case "valueOf", "getMaterial", "matchMaterial":
                if (!modern && c.descriptor.startsWith("(Ljava/lang/String;)")) {
                    return Call.to("legacy" + Character.toUpperCase(c.name.charAt(0)) + c.name.substring(1)
                            + "_Material", c.descriptor);
                }
                return c;
            default:
                return c;
        }
    }

    private final class Fix extends ClassVisitor {
        Fix(ClassVisitor next) {
            super(Opcodes.ASM9, next);
        }

        @Override public AnnotationVisitor visitAnnotation(String descriptor, boolean visible) {
            return constants(super.visitAnnotation(descriptor, visible));
        }

        @Override public FieldVisitor visitField(int access, String name, String descriptor, String signature,
                Object value) {
            return new FieldVisitor(Opcodes.ASM9, super.visitField(access, name, descriptor, signature, value)) {
                @Override public AnnotationVisitor visitAnnotation(String type, boolean visible) {
                    return constants(super.visitAnnotation(type, visible));
                }
            };
        }

        @Override public MethodVisitor visitMethod(int access, String name, String descriptor, String signature,
                String[] exceptions) {
            return new MethodVisitor(Opcodes.ASM9,
                    super.visitMethod(access, name, descriptor, signature, exceptions)) {
                @Override public AnnotationVisitor visitAnnotation(String type, boolean visible) {
                    return constants(super.visitAnnotation(type, visible));
                }

                @Override public void visitFieldInsn(int opcode, String owner, String field, String type) {
                    super.visitFieldInsn(opcode, owner, opcode == Opcodes.GETSTATIC ? constant(owner, field) : field,
                            type);
                }

                @Override public void visitMethodInsn(int opcode, String owner, String method, String type,
                        boolean itf) {
                    if (owner.equals("org/bukkit/WorldCreator") && method.equals("keepSpawnLoaded")
                            && type.endsWith(")V")) {
                        // Метод стал цепочечным: лишний результат убираем со стека.
                        super.visitMethodInsn(opcode, owner, method,
                                type.substring(0, type.length() - 1) + "Lorg/bukkit/WorldCreator;", itf);
                        super.visitInsn(Opcodes.POP);
                        return;
                    }
                    Call c = call(new Call(opcode, owner, method, type, itf));
                    super.visitMethodInsn(c.opcode, c.owner, c.name, c.descriptor, c.itf);
                }

                @Override public void visitLdcInsn(Object value) {
                    super.visitLdcInsn("com.mysql.jdbc.Driver".equals(value) ? "com.mysql.cj.jdbc.Driver" : value);
                }

                @Override public void visitInvokeDynamicInsn(String method, String type, Handle bootstrap,
                        Object... arguments) {
                    Object[] fixed = arguments;
                    for (int i = 0; i < arguments.length; i++) {
                        if (arguments[i] instanceof Handle h) {
                            Handle to = handle(h);
                            if (to != h) {
                                fixed = fixed == arguments ? Arrays.copyOf(arguments, arguments.length) : fixed;
                                fixed[i] = to;
                            }
                        }
                    }
                    super.visitInvokeDynamicInsn(method, type, bootstrap, fixed);
                }
            };
        }
    }

    /** Ссылка на метод ({@code Sound::valueOf}) — те же правила, что у вызова. */
    private Handle handle(Handle h) {
        int opcode = switch (h.getTag()) {
            case Opcodes.H_INVOKEVIRTUAL -> Opcodes.INVOKEVIRTUAL;
            case Opcodes.H_INVOKESTATIC -> Opcodes.INVOKESTATIC;
            case Opcodes.H_INVOKEINTERFACE -> Opcodes.INVOKEINTERFACE;
            default -> -1;
        };
        if (opcode < 0) {
            return h;
        }
        Call from = new Call(opcode, h.getOwner(), h.getName(), h.getDesc(), h.isInterface());
        Call to = call(from);
        if (to.equals(from)) {
            return h;
        }
        int tag = switch (to.opcode) {
            case Opcodes.INVOKESTATIC -> Opcodes.H_INVOKESTATIC;
            case Opcodes.INVOKEINTERFACE -> Opcodes.H_INVOKEINTERFACE;
            default -> Opcodes.H_INVOKEVIRTUAL;
        };
        return new Handle(tag, to.owner, to.name, to.descriptor, to.itf);
    }

    private AnnotationVisitor constants(AnnotationVisitor next) {
        return next == null ? null : new AnnotationVisitor(Opcodes.ASM9, next) {
            @Override public void visitEnum(String name, String descriptor, String value) {
                super.visitEnum(name, descriptor, constant(Type.getType(descriptor).getInternalName(), value));
            }

            @Override public AnnotationVisitor visitArray(String name) {
                return constants(super.visitArray(name));
            }

            @Override public AnnotationVisitor visitAnnotation(String name, String descriptor) {
                return constants(super.visitAnnotation(name, descriptor));
            }
        };
    }
}
