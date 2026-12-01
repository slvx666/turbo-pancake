winit-software run 1: renderer=software first_frame=81 ms chat_shown=170 ms WS=37.7 MiB peak=37.7 MiB private=10.7 MiB GPU dedicated=0 MiB shared=0 MiB CPU=0 %
winit-software run 2: renderer=software first_frame=70 ms chat_shown=146 ms WS=37.7 MiB peak=37.8 MiB private=10.9 MiB GPU dedicated=0 MiB shared=0 MiB CPU=0 %
winit-software run 3: renderer=software first_frame=68 ms chat_shown=129 ms WS=37.4 MiB peak=37.4 MiB private=10.4 MiB GPU dedicated=0 MiB shared=0 MiB CPU=0 %
winit-software p50: WS 37.7 MiB, private 10.7 MiB, peak WS 37.7 MiB, GPU dedicated 0 / shared 0 MiB, idle CPU 0 %; first run: frame 81 ms, chat 170 ms; warm p50: frame 68 ms, chat 129 ms
S7 profile trial PASS; runs=3 per renderer; settle_ms=8000; cpu_ms=5000; TLS/WSS + PostgreSQL; simulated audio; invisible desktop; foreground_samples=0
Host: Майкрософт Windows 11 Pro 10.0.28000; AMD Ryzen 5 5500                               ; RAM 31.9 GiB; GPU: NVIDIA GeForce RTX 2060 SUPER (driver 32.0.16.1714); client exe 41695232 bytes; commit 28a5906
