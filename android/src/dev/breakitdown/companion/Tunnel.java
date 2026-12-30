package dev.breakitdown.companion;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.LinkedBlockingDeque;
import java.util.concurrent.TimeUnit;

/**
 * Joins the page shown here with the computer, whichever of the two can reach the other. Many
 * firewalls keep the computer from being reached, so it connects to this device instead, and
 * the page's own connections go through those. It only passes bytes on: they are encrypted
 * between the page and the computer.
 */
final class Tunnel {
    /** Where the computer looks for the app. */
    static final int PORT = 8444;
    /** Where the page finds the computer: always the same, so what it keeps isn't lost. */
    static final int INSIDE = 8445;

    private final InetSocketAddress computer;
    private final ServerSocket outside, inside;
    private final LinkedBlockingDeque<Socket> ready = new LinkedBlockingDeque<>(8);
    private final Set<Socket> open = ConcurrentHashMap.newKeySet();
    private volatile boolean closed;

    Tunnel(InetSocketAddress computer, InetAddress here) throws IOException {
        this.computer = computer;
        outside = listen(new InetSocketAddress(here, PORT));
        try {
            inside = listen(new InetSocketAddress(InetAddress.getByName("127.0.0.1"), INSIDE));
        } catch (IOException e) {
            outside.close();
            throw e;
        }
        run(() -> {
            while (!closed) {
                Socket socket = outside.accept();
                // Others on the network have no business here.
                if (socket.getInetAddress().equals(computer.getAddress())) offer(socket);
                else socket.close();
            }
        });
        run(() -> {
            while (!closed) {
                Socket page = inside.accept();
                run(() -> join(page));
            }
        });
    }

    private static ServerSocket listen(InetSocketAddress at) throws IOException {
        ServerSocket socket = new ServerSocket();
        socket.setReuseAddress(true);
        socket.bind(at);
        return socket;
    }

    /** The newest go first: the older ones may be closed already. */
    private void offer(Socket socket) {
        open.add(socket);
        while (!ready.offerFirst(socket)) drop(ready.pollLast());
        if (closed) drop(socket);
    }

    private void drop(Socket socket) {
        if (socket == null) return;
        open.remove(socket);
        try {
            socket.close();
        } catch (IOException e) {
            // Closed enough.
        }
    }

    private void join(Socket page) throws IOException {
        open.add(page);
        Socket far = null;
        try {
            far = take();
            if (far == null) return;
            page.setTcpNoDelay(true);
            far.setTcpNoDelay(true);
            Socket to = far;
            run(() -> pass(page, to));
            pass(far, page);
        } finally {
            drop(page);
            drop(far);
        }
    }

    /** A connection to the computer: one that it opened, or else one from here, if it can be reached. */
    private Socket take() {
        long end = System.nanoTime() + TimeUnit.SECONDS.toNanos(12);
        boolean asked = false;
        try {
            while (!closed && System.nanoTime() < end) {
                Socket socket = ready.pollFirst(asked ? 1000 : 300, TimeUnit.MILLISECONDS);
                if (socket != null && alive(socket)) return socket;
                drop(socket);
                if (socket == null && !asked) {
                    asked = true;
                    run(() -> {
                        Socket direct = new Socket();
                        try {
                            direct.connect(computer, 5000);
                        } catch (IOException e) {
                            direct.close();
                            return;
                        }
                        offer(direct);
                    });
                }
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        return null;
    }

    /** The computer never speaks first, so anything but silence means that it has hung up. */
    private static boolean alive(Socket socket) {
        try {
            socket.setSoTimeout(1);
            socket.getInputStream().read();
            return false;
        } catch (SocketTimeoutException e) {
            try {
                socket.setSoTimeout(0);
                return true;
            } catch (IOException gone) {
                return false;
            }
        } catch (IOException e) {
            return false;
        }
    }

    private void pass(Socket from, Socket to) {
        try {
            InputStream in = from.getInputStream();
            OutputStream out = to.getOutputStream();
            byte[] part = new byte[32768];
            for (int n; (n = in.read(part)) >= 0; ) out.write(part, 0, n);
        } catch (IOException e) {
            // Either side is gone, so both are done.
        }
        drop(from);
        drop(to);
    }

    void close() {
        closed = true;
        for (ServerSocket socket : new ServerSocket[] {outside, inside}) {
            try {
                socket.close();
            } catch (IOException e) {
                // Closed enough.
            }
        }
        for (Socket socket : open) drop(socket);
    }

    private interface Work {
        void run() throws IOException;
    }

    private static void run(Work work) {
        Thread thread = new Thread(() -> {
            try {
                work.run();
            } catch (IOException e) {
                // That connection is lost. The page tries again.
            }
        });
        thread.setDaemon(true);
        thread.start();
    }
}
