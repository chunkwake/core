package net.minecraft.nbt;

/**
 * Разбор SNBT и NBT-подобных строк.
 *
 * <p>Поддерживает полноценный SNBT: compound'ы, списки, типизированные массивы
 * {@code [B;...]}/{@code [I;...]}/{@code [L;...]}, строки в кавычках с escape'ами,
 * числовые суффиксы {@code b/s/L/f/d} и старый формат нашей сериализации с
 * разделителем {@code =} (для совместимости с nightcore/ItemStack.toString).
 */
public final class TagParser {
    private TagParser() {
    }

    public static CompoundTag parseCompoundFully(String input) {
        if (input == null || input.isBlank()) {
            return new CompoundTag();
        }
        Tag tag = parseTag(input);
        return tag instanceof CompoundTag compound ? compound : new CompoundTag();
    }

    public static Tag parseTag(String input) {
        if (input == null || input.isBlank()) {
            return new CompoundTag();
        }
        Parser parser = new Parser(input.trim());
        Tag tag = parser.parseValue();
        parser.skipWhitespace();
        if (!parser.eof()) {
            throw new IllegalArgumentException("Trailing NBT data at " + parser.position());
        }
        return tag;
    }

    private static final class Parser {
        private final String input;
        private int pos;

        Parser(String input) {
            this.input = input;
        }

        int position() {
            return this.pos;
        }

        boolean eof() {
            return this.pos >= this.input.length();
        }

        char peek() {
            return this.pos < this.input.length() ? this.input.charAt(this.pos) : '\0';
        }

        char next() {
            if (this.pos >= this.input.length()) {
                throw new IllegalArgumentException("Unexpected end of NBT input");
            }
            return this.input.charAt(this.pos++);
        }

        void skipWhitespace() {
            while (!this.eof() && Character.isWhitespace(this.peek())) {
                this.pos++;
            }
        }

        Tag parseValue() {
            this.skipWhitespace();
            if (this.eof()) {
                throw new IllegalArgumentException("Expected NBT value");
            }
            char c = this.peek();
            if (c == '{') {
                return this.parseCompound();
            }
            if (c == '[') {
                return this.parseListOrArray();
            }
            if (c == '"' || c == '\'') {
                this.pos++;
                return StringTag.valueOf(this.parseQuoted(c));
            }
            return this.parsePrimitive();
        }

        CompoundTag parseCompound() {
            this.next();
            CompoundTag compound = new CompoundTag();
            this.skipWhitespace();
            if (this.peek() == '}') {
                this.pos++;
                return compound;
            }
            while (!this.eof()) {
                this.skipWhitespace();
                if (this.peek() == '}') {
                    this.pos++;
                    return compound;
                }
                String key = this.parseKey();
                this.skipWhitespace();
                char sep = this.next();
                if (sep != ':' && sep != '=') {
                    throw new IllegalArgumentException("Expected ':' or '=' after key at " + (this.pos - 1));
                }
                Tag value = this.parseValue();
                compound.put(key, value);
                this.skipWhitespace();
                char c = this.peek();
                if (c == ',') {
                    this.pos++;
                    this.skipWhitespace();
                    if (this.peek() == '}') {
                        this.pos++;
                        return compound;
                    }
                } else if (c == '}') {
                    this.pos++;
                    return compound;
                } else {
                    throw new IllegalArgumentException("Expected ',' or '}' at " + this.pos);
                }
            }
            throw new IllegalArgumentException("Unterminated compound");
        }

        String parseKey() {
            this.skipWhitespace();
            char c = this.peek();
            if (c == '"' || c == '\'') {
                this.pos++;
                return this.parseQuoted(c);
            }
            int start = this.pos;
            while (!this.eof()) {
                char ch = this.peek();
                if (ch == ':' || ch == '=' || Character.isWhitespace(ch) || ch == ',' || ch == '}') {
                    break;
                }
                this.pos++;
            }
            if (start == this.pos) {
                throw new IllegalArgumentException("Expected compound key at " + this.pos);
            }
            return this.input.substring(start, this.pos);
        }

        Tag parseListOrArray() {
            this.next();
            this.skipWhitespace();
            char type = this.peek();
            if ((type == 'B' || type == 'I' || type == 'L') && this.pos + 1 < this.input.length()
                    && this.input.charAt(this.pos + 1) == ';') {
                this.pos += 2;
                return this.parseTypedArray(type);
            }
            ListTag list = new ListTag();
            this.skipWhitespace();
            if (this.peek() == ']') {
                this.pos++;
                return list;
            }
            while (!this.eof()) {
                this.skipWhitespace();
                if (this.peek() == ']') {
                    this.pos++;
                    return list;
                }
                list.add(this.parseValue());
                this.skipWhitespace();
                char c = this.peek();
                if (c == ',') {
                    this.pos++;
                    this.skipWhitespace();
                    if (this.peek() == ']') {
                        this.pos++;
                        return list;
                    }
                } else if (c == ']') {
                    this.pos++;
                    return list;
                } else {
                    throw new IllegalArgumentException("Expected ',' or ']' at " + this.pos);
                }
            }
            throw new IllegalArgumentException("Unterminated list");
        }

        Tag parseTypedArray(char type) {
            java.util.List<Tag> values = new java.util.ArrayList<>();
            this.skipWhitespace();
            if (this.peek() == ']') {
                this.pos++;
            } else {
                while (!this.eof()) {
                    this.skipWhitespace();
                    if (this.peek() == ']') {
                        this.pos++;
                        break;
                    }
                    values.add(this.parseValue());
                    this.skipWhitespace();
                    char c = this.peek();
                    if (c == ',') {
                        this.pos++;
                    } else if (c == ']') {
                        this.pos++;
                        break;
                    } else {
                        throw new IllegalArgumentException("Expected ',' or ']' in typed array at " + this.pos);
                    }
                }
            }
            if (type == 'B') {
                byte[] bytes = new byte[values.size()];
                for (int i = 0; i < bytes.length; i++) {
                    bytes[i] = (byte) numericValue(values.get(i));
                }
                return new ByteArrayTag(bytes);
            }
            if (type == 'I') {
                int[] ints = new int[values.size()];
                for (int i = 0; i < ints.length; i++) {
                    ints[i] = (int) numericValue(values.get(i));
                }
                return new IntArrayTag(ints);
            }
            long[] longs = new long[values.size()];
            for (int i = 0; i < longs.length; i++) {
                longs[i] = numericValue(values.get(i));
            }
            return new LongArrayTag(longs);
        }

        private static long numericValue(Tag tag) {
            if (tag instanceof ByteTag value) {
                return value.getAsByte();
            }
            if (tag instanceof ShortTag value) {
                return value.getAsShort();
            }
            if (tag instanceof IntTag value) {
                return value.getAsInt();
            }
            if (tag instanceof LongTag value) {
                return value.getAsLong();
            }
            throw new IllegalArgumentException("Non-numeric typed array element: " + tag);
        }

        Tag parsePrimitive() {
            int start = this.pos;
            while (!this.eof()) {
                char c = this.peek();
                if (c == ',' || c == '}' || c == ']' || Character.isWhitespace(c)) {
                    break;
                }
                this.pos++;
            }
            String token = this.input.substring(start, this.pos);
            if (token.isEmpty()) {
                throw new IllegalArgumentException("Expected NBT token at " + start);
            }
            if (token.equals("true")) {
                return ByteTag.valueOf(true);
            }
            if (token.equals("false")) {
                return ByteTag.valueOf(false);
            }
            if (token.length() > 1) {
                char suffix = token.charAt(token.length() - 1);
                String number = token.substring(0, token.length() - 1);
                try {
                    switch (suffix) {
                        case 'b', 'B' -> {
                            return ByteTag.valueOf((byte) Long.parseLong(number));
                        }
                        case 's', 'S' -> {
                            return ShortTag.valueOf((short) Long.parseLong(number));
                        }
                        case 'l', 'L' -> {
                            return LongTag.valueOf(Long.parseLong(number));
                        }
                        case 'f', 'F' -> {
                            return FloatTag.valueOf(Float.parseFloat(number));
                        }
                        case 'd', 'D' -> {
                            return DoubleTag.valueOf(Double.parseDouble(number));
                        }
                        default -> {
                            // Не суффикс — пробуем обычные числа ниже.
                        }
                    }
                } catch (NumberFormatException ignored) {
                    // Оставляем как строку.
                }
            }
            try {
                return IntTag.valueOf(Integer.parseInt(token));
            } catch (NumberFormatException ignored) {
            }
            try {
                return LongTag.valueOf(Long.parseLong(token));
            } catch (NumberFormatException ignored) {
            }
            if (token.indexOf('.') >= 0 || token.indexOf('e') >= 0 || token.indexOf('E') >= 0) {
                try {
                    return DoubleTag.valueOf(Double.parseDouble(token));
                } catch (NumberFormatException ignored) {
                }
            }
            return StringTag.valueOf(token);
        }

        String parseQuoted(char quote) {
            StringBuilder out = new StringBuilder();
            while (!this.eof()) {
                char c = this.next();
                if (c == quote) {
                    return out.toString();
                }
                if (c != '\\') {
                    out.append(c);
                    continue;
                }
                if (this.eof()) {
                    break;
                }
                char escaped = this.next();
                switch (escaped) {
                    case '"', '\'', '\\', '/' -> out.append(escaped);
                    case 'n' -> out.append('\n');
                    case 'r' -> out.append('\r');
                    case 't' -> out.append('\t');
                    case 'b' -> out.append('\b');
                    case 'f' -> out.append('\f');
                    case 'u' -> {
                        if (this.pos + 4 <= this.input.length()) {
                            String hex = this.input.substring(this.pos, this.pos + 4);
                            try {
                                out.append((char) Integer.parseInt(hex, 16));
                                this.pos += 4;
                            } catch (NumberFormatException ignored) {
                                out.append('u');
                            }
                        } else {
                            out.append('u');
                        }
                    }
                    default -> out.append(escaped);
                }
            }
            throw new IllegalArgumentException("Unterminated quoted string");
        }
    }
}
