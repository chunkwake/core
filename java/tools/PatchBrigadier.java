import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/**
 * Патчи Brigadier как в Paper:
 * <ul>
 *   <li>{@code CommandNode.requirement} становится public (DreamDisplays читает
 *       поле напрямую);</li>
 *   <li>в {@code CommandNode} добавляется {@code removeCommand(String)} —
 *       Paper-метод, которым CraftEngine (cloud-paper) снимает свои команды
 *       при выключении и перезагрузке.</li>
 * </ul>
 *
 * <p>Патч меняет только access_flags поля и дописывает один метод в
 * {@code CommandNode.class}; остальной байткод не трогается.
 *
 * <p>Использование: {@code <brigadier.jar> <выходной каталог>}.
 */
public final class PatchBrigadier {
    private static final int ACC_PRIVATE = 0x0002;
    private static final int ACC_PUBLIC = 0x0001;
    private static final String TARGET = "com/mojang/brigadier/tree/CommandNode.class";

    public static void main(String[] args) throws Exception {
        if (args.length != 2) {
            throw new IllegalArgumentException("usage: PatchBrigadier <brigadier.jar> <outdir>");
        }
        Path out = Path.of(args[1]).resolve(TARGET);
        byte[] patched = null;
        try (ZipInputStream zip = new ZipInputStream(Files.newInputStream(Path.of(args[0])))) {
            for (ZipEntry entry; (entry = zip.getNextEntry()) != null; ) {
                if (!entry.getName().equals(TARGET)) {
                    continue;
                }
                byte[] original = zip.readAllBytes();
                patched = patch(original, "requirement");
                break;
            }
        }
        if (patched == null) {
            throw new IllegalStateException("CommandNode.class not found in " + args[0]);
        }
        Files.createDirectories(out.getParent());
        Files.write(out, patched);
        System.out.println("patched " + TARGET + " (" + patched.length + " bytes)");
    }

    /**
     * Патчит class-файл CommandNode: делает private поле {@code fieldName}
     * публичным и добавляет {@code public void removeCommand(String)}.
     */
    static byte[] patch(byte[] b, String fieldName) throws IOException {
        if (readU4(b, 0) != 0xCAFEBABE) {
            throw new IOException("not a class file");
        }
        ConstantPool cp = ConstantPool.parse(b);
        int fieldPatchOffset = patchFieldAccess(b, cp, fieldName);
        if (fieldPatchOffset < 0) {
            throw new IOException("field " + fieldName + " not found");
        }
        return injectRemoveCommand(b, cp);
    }

    private static int patchFieldAccess(byte[] b, ConstantPool cp, String fieldName)
            throws IOException {
        DataInputStream in = new DataInputStream(new ByteArrayInputStream(b));
        skip(in, cp.endOffset);
        in.readUnsignedShort(); // access
        in.readUnsignedShort(); // this
        in.readUnsignedShort(); // super
        int interfaces = in.readUnsignedShort();
        in.skipBytes(interfaces * 2);
        int fields = in.readUnsignedShort();
        int patchedOffset = -1;
        for (int f = 0; f < fields; f++) {
            int fieldStart = b.length - in.available();
            int access = in.readUnsignedShort();
            int nameIndex = in.readUnsignedShort();
            in.readUnsignedShort(); // descriptor
            skipAttributes(in);
            if (patchedOffset < 0 && fieldName.equals(cp.utf8.get(nameIndex))) {
                patchedOffset = fieldStart;
                b[patchedOffset] = (byte) (((access & ~ACC_PRIVATE) | ACC_PUBLIC) >>> 8);
                b[patchedOffset + 1] = (byte) ((access & ~ACC_PRIVATE) | ACC_PUBLIC);
            }
        }
        return patchedOffset;
    }

    private static byte[] injectRemoveCommand(byte[] b, ConstantPool cp) throws IOException {
        // Дочитываем структуру до методов: fields_count уже пройден в
        // patchFieldAccess, здесь повторяем разбор, чтобы получить offsets.
        DataInputStream in = new DataInputStream(new ByteArrayInputStream(b));
        skip(in, cp.endOffset);
        in.readUnsignedShort(); // access
        in.readUnsignedShort(); // this
        in.readUnsignedShort(); // super
        int interfaces = in.readUnsignedShort();
        in.skipBytes(interfaces * 2);
        int fields = in.readUnsignedShort();
        for (int f = 0; f < fields; f++) {
            in.readUnsignedShort();
            in.readUnsignedShort();
            in.readUnsignedShort();
            skipAttributes(in);
        }
        int methodsCountOffset = b.length - in.available();
        int methods = in.readUnsignedShort();
        for (int m = 0; m < methods; m++) {
            in.readUnsignedShort();
            in.readUnsignedShort();
            in.readUnsignedShort();
            skipAttributes(in);
        }
        int insertionOffset = b.length - in.available();

        int nameIndex = cp.utf8("removeCommand", true);
        int descriptorIndex = cp.utf8("(Ljava/lang/String;)V", true);
        int codeIndex = cp.utf8("Code", true);
        String node = "com/mojang/brigadier/tree/CommandNode";
        int children = cp.memberRef(9, node, "children", "Ljava/util/Map;");
        int literals = cp.memberRef(9, node, "literals", "Ljava/util/Map;");
        int arguments = cp.memberRef(9, node, "arguments", "Ljava/util/Map;");
        int mapRemove = cp.memberRef(11, "java/util/Map", "remove",
                "(Ljava/lang/Object;)Ljava/lang/Object;");

        ByteArrayOutputStream code = new ByteArrayOutputStream();
        for (int field : new int[] {children, literals, arguments}) {
            code.write(0x2a); // aload_0
            code.write(0xb4); // getfield
            writeU2(code, field);
            code.write(0x2b); // aload_1
            code.write(0xb9); // invokeinterface
            writeU2(code, mapRemove);
            code.write(2); // count аргументов (receiver + name)
            code.write(0);
            code.write(0x57); // pop
        }
        code.write(0xb1); // return
        byte[] instructions = code.toByteArray();

        ByteArrayOutputStream method = new ByteArrayOutputStream();
        writeU2(method, ACC_PUBLIC);
        writeU2(method, nameIndex);
        writeU2(method, descriptorIndex);
        writeU2(method, 1); // attributes_count
        writeU2(method, codeIndex);
        writeU4(method, 12 + instructions.length);
        writeU2(method, 2); // max_stack
        writeU2(method, 2); // max_locals: this + String
        writeU4(method, instructions.length);
        method.write(instructions);
        writeU2(method, 0); // exception_table_length
        writeU2(method, 0); // code attributes_count

        ByteArrayOutputStream out = new ByteArrayOutputStream(b.length + 256);
        out.write(b, 0, 8);
        writeU2(out, cp.nextIndex);
        out.write(b, 10, cp.endOffset - 10);
        out.write(cp.extra.toByteArray());
        out.write(b, cp.endOffset, methodsCountOffset - cp.endOffset);
        writeU2(out, methods + 1);
        out.write(b, methodsCountOffset + 2, insertionOffset - (methodsCountOffset + 2));
        out.write(method.toByteArray());
        out.write(b, insertionOffset, b.length - insertionOffset);
        return out.toByteArray();
    }

    private static void skipAttributes(DataInputStream in) throws IOException {
        int attributes = in.readUnsignedShort();
        for (int a = 0; a < attributes; a++) {
            in.readUnsignedShort();
            int length = in.readInt();
            in.skipBytes(length);
        }
    }

    private static void skip(DataInputStream in, int count) throws IOException {
        int remaining = count;
        while (remaining > 0) {
            int skipped = in.skipBytes(remaining);
            if (skipped <= 0) {
                throw new IOException("unexpected end of class file");
            }
            remaining -= skipped;
        }
    }

    private static int readU4(byte[] b, int offset) {
        return ((b[offset] & 0xff) << 24) | ((b[offset + 1] & 0xff) << 16)
                | ((b[offset + 2] & 0xff) << 8) | (b[offset + 3] & 0xff);
    }

    private static void writeU2(ByteArrayOutputStream out, int value) {
        out.write((value >>> 8) & 0xff);
        out.write(value & 0xff);
    }

    private static void writeU4(ByteArrayOutputStream out, int value) {
        out.write((value >>> 24) & 0xff);
        out.write((value >>> 16) & 0xff);
        out.write((value >>> 8) & 0xff);
        out.write(value & 0xff);
    }

    /** Разобранный constant pool класса и буфер для новых записей. */
    private static final class ConstantPool {
        final Map<Integer, String> utf8 = new HashMap<>();
        final Map<Integer, Integer> classToUtf8 = new HashMap<>();
        final Map<Integer, int[]> nameAndType = new HashMap<>();
        final List<MemberRef> members = new ArrayList<>();
        final ByteArrayOutputStream extra = new ByteArrayOutputStream();
        final DataOutputStream extraOut = new DataOutputStream(extra);
        int endOffset;
        int nextIndex;

        static ConstantPool parse(byte[] b) throws IOException {
            ConstantPool cp = new ConstantPool();
            DataInputStream in = new DataInputStream(new ByteArrayInputStream(b));
            in.readInt(); // magic
            in.readUnsignedShort(); // minor
            in.readUnsignedShort(); // major
            int count = in.readUnsignedShort();
            for (int i = 1; i < count; i++) {
                int tag = in.readUnsignedByte();
                switch (tag) {
                    case 1 -> cp.utf8.put(i, in.readUTF());
                    case 3, 4 -> in.skipBytes(4);
                    case 5, 6 -> {
                        in.skipBytes(8);
                        i++;
                    }
                    case 7 -> cp.classToUtf8.put(i, in.readUnsignedShort());
                    case 8, 16, 19, 20 -> in.skipBytes(2);
                    case 9, 10, 11 -> {
                        int classIndex = in.readUnsignedShort();
                        int natIndex = in.readUnsignedShort();
                        cp.members.add(new MemberRef(i, tag, classIndex, natIndex));
                    }
                    case 12 -> {
                        int name = in.readUnsignedShort();
                        int desc = in.readUnsignedShort();
                        cp.nameAndType.put(i, new int[] {name, desc});
                    }
                    case 15 -> in.skipBytes(3);
                    case 17, 18 -> in.skipBytes(4);
                    default -> throw new IOException("unknown constant pool tag " + tag);
                }
            }
            cp.endOffset = b.length - in.available();
            cp.nextIndex = count;
            return cp;
        }

        int utf8(String value, boolean add) throws IOException {
            for (Map.Entry<Integer, String> entry : this.utf8.entrySet()) {
                if (value.equals(entry.getValue())) {
                    return entry.getKey();
                }
            }
            if (!add) {
                return -1;
            }
            int index = this.nextIndex++;
            this.utf8.put(index, value);
            this.extraOut.writeByte(1);
            this.extraOut.writeUTF(value);
            return index;
        }

        int clazz(String internalName, boolean add) throws IOException {
            for (Map.Entry<Integer, Integer> entry : this.classToUtf8.entrySet()) {
                if (internalName.equals(this.utf8.get(entry.getValue()))) {
                    return entry.getKey();
                }
            }
            if (!add) {
                return -1;
            }
            int nameIndex = this.utf8(internalName, true);
            int index = this.nextIndex++;
            this.classToUtf8.put(index, nameIndex);
            this.extraOut.writeByte(7);
            this.extraOut.writeShort(nameIndex);
            return index;
        }

        int nameAndType(String name, String descriptor, boolean add) throws IOException {
            for (Map.Entry<Integer, int[]> entry : this.nameAndType.entrySet()) {
                String existingName = this.utf8.get(entry.getValue()[0]);
                String existingDesc = this.utf8.get(entry.getValue()[1]);
                if (name.equals(existingName) && descriptor.equals(existingDesc)) {
                    return entry.getKey();
                }
            }
            if (!add) {
                return -1;
            }
            int nameIndex = this.utf8(name, true);
            int descIndex = this.utf8(descriptor, true);
            int index = this.nextIndex++;
            this.nameAndType.put(index, new int[] {nameIndex, descIndex});
            this.extraOut.writeByte(12);
            this.extraOut.writeShort(nameIndex);
            this.extraOut.writeShort(descIndex);
            return index;
        }

        int memberRef(int tag, String owner, String name, String descriptor)
                throws IOException {
            for (MemberRef ref : this.members) {
                if (ref.tag != tag) {
                    continue;
                }
                int ownerNameIndex = this.classToUtf8.getOrDefault(ref.classIndex, -1);
                if (!owner.equals(this.utf8.get(ownerNameIndex))) {
                    continue;
                }
                int[] nat = this.nameAndType.get(ref.natIndex);
                if (nat == null) {
                    continue;
                }
                if (name.equals(this.utf8.get(nat[0]))
                        && descriptor.equals(this.utf8.get(nat[1]))) {
                    return ref.index;
                }
            }
            int classIndex = this.clazz(owner, true);
            int natIndex = this.nameAndType(name, descriptor, true);
            int index = this.nextIndex++;
            this.members.add(new MemberRef(index, tag, classIndex, natIndex));
            this.extraOut.writeByte(tag);
            this.extraOut.writeShort(classIndex);
            this.extraOut.writeShort(natIndex);
            return index;
        }
    }

    private record MemberRef(int index, int tag, int classIndex, int natIndex) {
    }
}
