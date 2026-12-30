package dev.breakitdown.companion;

import java.security.MessageDigest;
import java.util.Base64;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** What the computer's QR code says: where to go, and the certificate to expect there. */
final class Code {
    private static final Pattern FORM = Pattern.compile("https://((\\d{1,3})\\.(\\d{1,3})\\.\\d{1,3}\\.\\d{1,3}):(\\d{1,5})/([0-9a-f]{32})#([A-Za-z0-9_-]{43})");

    /** The computer's own address. */
    final String host;
    final int port;
    /** The page, through the tunnel. */
    final String link;
    private final byte[] fingerprint;

    private Code(String host, int port, String secret, byte[] fingerprint) {
        this.host = host;
        this.port = port;
        link = "https://127.0.0.1:" + Tunnel.INSIDE + "/" + secret;
        this.fingerprint = fingerprint;
    }

    /** Null if it is some other code. Only private addresses are accepted, as on the computer. */
    static Code read(String text) {
        Matcher m = FORM.matcher(text == null ? "" : text);
        if (!m.matches()) return null;
        int a = Integer.parseInt(m.group(2)), b = Integer.parseInt(m.group(3));
        boolean near = a == 10 || a == 172 && b >= 16 && b <= 31 || a == 192 && b == 168;
        if (!near) return null;
        try {
            return new Code(m.group(1), Integer.parseInt(m.group(4)), m.group(5), Base64.getUrlDecoder().decode(m.group(6)));
        } catch (IllegalArgumentException e) {
            return null;
        }
    }

    boolean trusts(byte[] certificate) {
        try {
            return MessageDigest.isEqual(fingerprint, MessageDigest.getInstance("SHA-256").digest(certificate));
        } catch (java.security.NoSuchAlgorithmException e) {
            return false;
        }
    }

    /** Whether an address is on the computer of this code. */
    boolean covers(String address) {
        return address != null && address.startsWith(link.substring(0, link.lastIndexOf('/') + 1));
    }
}
