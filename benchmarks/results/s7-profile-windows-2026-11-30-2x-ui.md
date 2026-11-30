winit-software run 1: renderer=software first_frame=68 ms chat_shown=142 ms WS=36.3 MiB peak=36.4 MiB private=10.3 MiB GPU dedicated=0 MiB shared=0 MiB CPU=0 %
winit-software run 2: renderer=software first_frame=65 ms chat_shown=157 ms WS=36.2 MiB peak=36.2 MiB private=10.1 MiB GPU dedicated=0 MiB shared=0 MiB CPU=0 %
winit-software run 3: renderer=software first_frame=68 ms chat_shown=129 ms WS=36.2 MiB peak=36.3 MiB private=10.3 MiB GPU dedicated=0 MiB shared=0 MiB CPU=0 %
winit-software p50: WS 36.2 MiB, private 10.3 MiB, peak WS 36.3 MiB, GPU dedicated 0 / shared 0 MiB, idle CPU 0 %; first run: frame 68 ms, chat 142 ms; warm p50: frame 65 ms, chat 129 ms
S7 profile trial PASS; runs=3 per renderer; settle_ms=8000; cpu_ms=5000; TLS/WSS + PostgreSQL; simulated audio; invisible desktop; foreground_samples=0
Host: the development machine (Windows 11); client exe 39560192 bytes; commit e5044fc + this session's changes
