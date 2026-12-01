winit-software run 1: renderer=software first_frame=54 ms chat_shown=203 ms WS=35.4 MiB peak=35.5 MiB private=10.3 MiB GPU dedicated=0 MiB shared=0 MiB CPU=0 %
winit-software run 2: renderer=software first_frame=188 ms chat_shown=1190 ms WS=35.3 MiB peak=35.3 MiB private=10.1 MiB GPU dedicated=0 MiB shared=0 MiB CPU=0 %
winit-software run 3: renderer=software first_frame=68 ms chat_shown=530 ms WS=35.3 MiB peak=35.4 MiB private=10.1 MiB GPU dedicated=0 MiB shared=0 MiB CPU=0 %
winit-software p50: WS 35.3 MiB, private 10.1 MiB, peak WS 35.4 MiB, GPU dedicated 0 / shared 0 MiB, idle CPU 0 %; first run: frame 54 ms, chat 203 ms; warm p50: frame 68 ms, chat 530 ms
S7 profile trial PASS; runs=3 per renderer; settle_ms=8000; cpu_ms=5000; TLS/WSS + PostgreSQL; simulated audio; invisible desktop; foreground_samples=0
Host: the development machine (Windows 11); client exe 35219456 bytes; commit c2399ec
