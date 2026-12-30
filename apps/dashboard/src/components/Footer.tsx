import Link from "next/link";
import { RippleMark } from "./RippleMark";

export function Footer() {
  return (
    <footer className="mt-24 border-t border-sky-400/10 bg-navy-950/60">
      <div className="mx-auto flex max-w-7xl flex-col gap-6 px-4 py-10 text-sm text-slate-400 sm:flex-row sm:items-center sm:justify-between sm:px-6">
        <div className="flex items-center gap-2.5 text-slate-200">
          <RippleMark size={22} />
          <span className="font-semibold">Ripple Music</span>
          <span className="text-slate-500">• Distributed Rust Audio Ecosystem</span>
        </div>
        <div className="flex flex-wrap gap-5">
          <Link href="/features" className="hover:text-cyan-300">Features</Link>
          <Link href="/commands" className="hover:text-cyan-300">Commands</Link>
          <Link href="/docs" className="hover:text-cyan-300">Docs</Link>
          <Link href="/status" className="hover:text-cyan-300">Status</Link>
          <Link href="/dashboard" className="hover:text-cyan-300">Dashboard</Link>
        </div>
      </div>
    </footer>
  );
}
