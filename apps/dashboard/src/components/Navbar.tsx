"use client";

import Link from "next/link";
import { usePathname } from "next/navigation";
import { RippleMark } from "./RippleMark";
import { API_URL } from "@/lib/api";

const LINKS = [
  { href: "/features", label: "Features" },
  { href: "/commands", label: "Commands" },
  { href: "/docs", label: "Docs" },
  { href: "/status", label: "Status" },
  { href: "/dashboard", label: "Dashboard" },
];

export function Navbar() {
  const pathname = usePathname();
  return (
    <header className="sticky top-0 z-50 border-b border-sky-400/15 bg-navy-950/75 backdrop-blur-xl">
      <div className="mx-auto flex h-16 max-w-7xl items-center justify-between px-4 sm:px-6">
        <Link href="/" className="flex items-center gap-2.5 text-lg font-semibold tracking-tight text-white">
          <RippleMark size={28} />
          <span>Ripple</span>
        </Link>

        <nav className="hidden items-center gap-1 md:flex" aria-label="Primary">
          {LINKS.map((l) => {
            const active = pathname === l.href || (l.href !== "/" && pathname.startsWith(l.href));
            return (
              <Link
                key={l.href}
                href={l.href}
                className={`rounded-lg px-3 py-1.5 text-sm font-medium transition-colors ${
                  active
                    ? "bg-sky-500/15 text-cyan-300"
                    : "text-slate-300 hover:bg-white/5 hover:text-white"
                }`}
              >
                {l.label}
              </Link>
            );
          })}
        </nav>

        <div className="flex items-center gap-2.5">
          <a
            href={`${API_URL}/api/v1/auth/login`}
            className="rounded-lg bg-gradient-to-r from-sky-500 to-cyan-400 px-3.5 py-1.5 text-sm font-semibold text-navy-950 shadow-lg shadow-sky-500/20 transition hover:brightness-110"
          >
            Login with Discord
          </a>
        </div>
      </div>
    </header>
  );
}
