package dev.chunkwake.bridge;

import java.util.UUID;

/** Настоящий подписанный профиль Notch из session server для тестов. */
final class ProfileFixtures {
    static final String NAME = "Notch";
    static final String ID_HEX = "069a79f444e94726a5befca90e38aaf5";
    static final UUID ID = new UUID(0x069a79f444e94726L, (long) 0xa5befca90e38aaf5L);
    static final String TEXTURES_VALUE =
            "ewogICJ0aW1lc3RhbXAiIDogMTc5NzkxNDU5NTU2MCwKICAicHJvZmlsZUlkIiA6ICIwNjlhNzlmNDQ0ZTk0NzI2YTViZWZjYTkwZTM4YWFmNSIsCiAgInByb2ZpbGVOYW1lIiA6ICJOb3RjaCIsCiAgInNpZ25hdHVyZVJlcXVpcmVkIiA6IHRydWUsCiAgInRleHR1cmVzIiA6IHsKICAgICJTS0lOIiA6IHsKICAgICAgInVybCIgOiAiaHR0cDovL3RleHR1cmVzLm1pbmVjcmFmdC5uZXQvdGV4dHVyZS8yOTIwMDlhNDkyNWI1OGYwMmM3N2RhZGMzZWNlZjA3ZWE0Yzc0NzJmNjRlMGZkYzMyY2U1NTIyNDg5MzYyNjgwIgogICAgfQogIH0KfQ==";
    static final String TEXTURES_SIGNATURE =
            "M6rYtmrzGHpAeSCkMU2jyxJ0gEPlDRd6jl25kVvPQMEbKxyVyInivyhNNqaz8Pu/kC/SO9Y2ToBFX9PLmJAavDbP/W+quZN2CQCyi3oS4eM0TeTNzbMpsE1WeBz6LN+IvI9r2w7KEORzd2CcvO3vy9Nq8JNDlQc/Lhfq26lD9eRb5XCLPKFYmtuo2iLhu96+/k04OYohDnW2xcwYCHPL0mEkESBb3709RXA+rtD4ulrIUFKYTIPbOB+mAmFn5gy994memazR47MwT544J1gBgve8jjIhBpOzUx12jP+heKApp0HXz51RDcP6Nv84Qqvh8wnbT2LVvaSW3xM+u72JYMxe9WxfBLI6VqfHIGkVJi2N5a754rQ9tFFfGCMJTQAdAn5RdD5cm/NTs6Oq/iCe6nq0CkqI6qyn1zNKfv4Aba5vgthnxJcRJc4k4wKpWXthDNeEnxb1wcdgC/BVypEndt/SxD2TmEzDAmyHdlxvwBoQyFpPcJ3FpMgcztiCsPU/lfRYglOYugJY0I0aLgTrHrGbtuQe9nFwLDXY3b7VIfIgA0lM8qXywITX3rsEK3d9dwpqtmXEURTD+X8wZwg4N/VtjOEd/acgnLd2v9hfANIEXROE7CajIwC2Gk9nPx2LOmj2TwYu/1T21Aqltfn6Tflevw0V8bHHgqq4CaQxH6A=";

    static String profileJson(String value, String signature) {
        return "{\"id\":\"" + ID_HEX + "\",\"name\":\"" + NAME + "\",\"properties\":[{"
                + "\"name\":\"textures\",\"value\":\"" + value + "\""
                + (signature == null ? "" : ",\"signature\":\"" + signature + "\"")
                + "}]}";
    }

    private ProfileFixtures() {}
}
