package dev.chunkwake.bridge;

import com.destroystokyo.paper.profile.ProfileProperty;
import java.nio.charset.StandardCharsets;
import java.security.KeyFactory;
import java.security.PublicKey;
import java.security.Signature;
import java.security.spec.X509EncodedKeySpec;
import java.util.Base64;

/**
 * Проверка подписи свойств профиля ключами Mojang. Ключи взяты из
 * {@code https://api.minecraftservices.com/publickeys} (profilePropertyKeys);
 * подпись — RSA SHA-1 от UTF-8 значения свойства, как в authlib
 * {@code MinecraftServicesKeyInfo.validateProperty}.
 */
final class ProfileSignatures {
    private static final String[] PUBLIC_KEYS = {
        "MIICIjANBgkqhkiG9w0BAQEFAAOCAg8AMIICCgKCAgEAylB4B6m5lz7jwrcFz6Fd/fnfUhcvlxsTSn5kIK/2aGG1C3kMy4VjhwlxF6BFUSnfxhNswPjh3ZitkBxEAFY25uzkJFRwHwVA9mdwjashXILtR6OqdLXXFVyUPIURLOSWqGNBtb08EN5fMnG8iFLgEJIBMxs9BvF3s3/FhuHyPKiVTZmXY0WY4ZyYqvoKR+XjaTRPPvBsDa4WI2u1zxXMeHlodT3lnCzVvyOYBLXL6CJgByuOxccJ8hnXfF9yY4F0aeL080Jz/3+EBNG8RO4ByhtBf4Ny8NQ6stWsjfeUIvH7bU/4zCYcYOq4WrInXHqS8qruDmIl7P5XXGcabuzQstPf/h2CRAUpP/PlHXcMlvewjmGU6MfDK+lifScNYwjPxRo4nKTGFZf/0aqHCh/EAsQyLKrOIYRE0lDG3bzBh8ogIMLAugsAfBb6M3mqCqKaTMAf/VAjh5FFJnjS+7bE+bZEV0qwax1CEoPPJL1fIQjOS8zj086gjpGRCtSy9+bTPTfTR/SJ+VUB5G2IeCItkNHpJX2ygojFZ9n5Fnj7R9ZnOM+L8nyIjPu3aePvtcrXlyLhH/hvOfIOjPxOlqW+O5QwSFP4OEcyLAUgDdUgyW36Z5mB285uKW/ighzZsOTevVUG2QwDItObIV6i8RCxFbN2oDHyPaO5j1tTaBNyVt8CAwEAAQ==",
        "MIICIjANBgkqhkiG9w0BAQEFAAOCAg8AMIICCgKCAgEAra4Y2wu3rWEW7cDTDRRd4IvUD140Y12SaG3k4V3UwT/pDnnX5itOcYiZA0qf4VCpJDp2PifOL+Pr/ph/G9/6ZoIxkBeGENo+S7i9BqizJy9cmZocpyx+RkZaw9+frCGNLuYLrxziNWiXFACJSg2mHACR7+6NkGN8d/16/3PxMnvGSyLT7JKGUgqj1Q3oW7k+NLXR9sw6oRELOcnUvZVa2bcglv8vlcyPqqnBhydLfHI85Z5WnIYZviZ3Bb4dv5Fme726BGOtEY7kz40RfiwjT3xYKYKPJUS3/crPX6eugmWyrWdddKaePrW88bp17Z5NIStlJ5KJJk4coha8O+P7onDqmbHwLqPTeR51njkgZ+DJWT6fz8ku9OWQn6I/FxqN14iYIghDJijmKvEwsI7FJ5X2ttPXEvBYLmpj2j0lQQcUIqH7hkiZ+mCW0GYawJgbAeNAraM9sP+76MyAGITtAsXv1IQmah+7OeDJOToG2Kb1Dl0Va+HiP9MPpcnO7kbn6dqAyhNvRNmHnsUOiEcLhW9Rk7xz87IBV/cGKbUDgxu8cYY0P512DWt5+Jmr8W10FDFdLmkJt1taWxNxApM2CiFPCimk02koyLZDW9nqpWNw6qS/TOYPdz438qEuamtYUJ+u6WhBjK8xAJEAt5k3gDKX+nlTiG3N6se09D62fS8CAwEAAQ=="
    };

    private static volatile PublicKey[] keys;

    private ProfileSignatures() {}

    /** Проверяет, что подпись свойства сделана одним из ключей Mojang. */
    static boolean hasValidSignature(ProfileProperty property) {
        if (property == null || !property.isSigned()) {
            return false;
        }
        return hasValidSignature(property.getValue(), property.getSignature());
    }

    static boolean hasValidSignature(String value, String signature) {
        if (value == null || signature == null || signature.isEmpty()) {
            return false;
        }
        byte[] raw;
        try {
            raw = Base64.getDecoder().decode(signature);
        } catch (IllegalArgumentException e) {
            return false;
        }
        byte[] data = value.getBytes(StandardCharsets.UTF_8);
        for (PublicKey key : keys()) {
            try {
                Signature verifier = Signature.getInstance("SHA1withRSA");
                verifier.initVerify(key);
                verifier.update(data);
                if (verifier.verify(raw)) {
                    return true;
                }
            } catch (Exception ignored) {
                // Другой ключ или неподходящий алгоритм — пробуем следующий.
            }
        }
        return false;
    }

    private static PublicKey[] keys() {
        PublicKey[] loaded = keys;
        if (loaded != null) {
            return loaded;
        }
        synchronized (ProfileSignatures.class) {
            if (keys != null) {
                return keys;
            }
            PublicKey[] out = new PublicKey[PUBLIC_KEYS.length];
            int count = 0;
            KeyFactory factory;
            try {
                factory = KeyFactory.getInstance("RSA");
            } catch (Exception e) {
                keys = new PublicKey[0];
                return keys;
            }
            for (String encoded : PUBLIC_KEYS) {
                try {
                    byte[] der = Base64.getDecoder().decode(encoded);
                    out[count++] = factory.generatePublic(new X509EncodedKeySpec(der));
                } catch (Exception ignored) {
                    // Повреждённый ключ не должен ломать загрузку профиля.
                }
            }
            PublicKey[] trimmed = java.util.Arrays.copyOf(out, count);
            keys = trimmed;
            return trimmed;
        }
    }
}
