#!/usr/bin/env python3
"""Train hillsim's learned player (the pilot `net:FILE`).

The games come from `hillsim selfplay`, which writes each decision as
numbers (sim/src/net.rs says what they mean, sim/src/selfplay.rs how they
are laid out on disk). This script only runs the network on them:

    train.py imitate  --data DIR... --cards DIR --decks DECK... --out W.bin
        a new network that picks what the recorded pilot picked
    train.py selfplay --hillsim BIN --start W.bin --cards DIR --decks DECK...
                      --work DIR --keep DIR
        self-play: the network plays itself (and a few fixed pilots), and
        is moved towards the choices that won (PPO); with
        --label net-look:CURRENT also towards what its own lookahead
        would have chosen
    train.py parity   --weights W.bin --data DIR --cards DIR
        the scores for the first decisions of DIR, to compare with
        `hillsim selfplay --parity W.bin --out DIR`

Needs numpy and torch (CPU is enough).
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

DEC = np.dtype(
    [
        ("game", "<u4"),
        ("seat", "u1"),
        ("z", "i1"),
        ("n_elem", "u1"),
        ("n_opt", "u1"),
        ("chosen", "u1"),
        ("label", "u1"),
        ("subject", "u1"),
        ("deck", "u1"),
        ("logp", "<f4"),
        ("value", "<f4"),
        ("turn", "u1"),
        ("other", "u1"),
        ("flags", "u1"),
        ("pad", "u1"),
    ]
)
NONE = 255


class Cards:
    """The card table `hillsim selfplay --cards` wrote."""

    def __init__(self, path):
        with open(os.path.join(path, "cards.json")) as f:
            meta = json.load(f)
        self.names = meta["names"]
        self.sizes = {k: meta[k] for k in ("ng", "ns", "ni", "nk", "nn", "groups")}
        self.on = meta["on"]
        self.table = np.fromfile(os.path.join(path, "cards.bin"), dtype=np.uint8).reshape(len(self.names), self.sizes["ns"])


def deck_cards(paths):
    """Card names in deck files (main deck and sideboard), in order."""
    names = []
    for p in paths:
        with open(p) as f:
            for line in f:
                parts = line.strip().split(" ", 1)
                if len(parts) == 2 and parts[0].isdigit() and parts[1] not in names:
                    names.append(parts[1])
    return names


class Data:
    """Decisions from one or more output directories of `hillsim selfplay`."""

    def __init__(self, dirs, sizes, cards=None):
        ng, ni, nn_ = sizes["ng"], sizes["ni"], sizes["nn"]
        dec, g, elem, opt, ref = [], [], [], [], []
        base = 0
        for d in dirs:
            with open(os.path.join(d, "meta.json")) as f:
                count = json.load(f).get("cards")
            # Cards are written by number: the table has to be the same build's.
            if cards is not None and count is not None and count != cards:
                raise SystemExit(f"{d} was written with {count} cards, the card table has {cards}: write the table again (hillsim selfplay --cards)")
            x = np.fromfile(os.path.join(d, "dec.bin"), dtype=DEC)
            # Games of different directories must not share a number.
            x["game"] += base
            base = int(x["game"].max()) + 1 if len(x) else base
            dec.append(x)
            g.append(np.fromfile(os.path.join(d, "g.bin"), dtype=np.uint8).reshape(-1, ng))
            elem.append(np.fromfile(os.path.join(d, "elem.bin"), dtype=np.uint8).reshape(-1, 32))
            opt.append(np.fromfile(os.path.join(d, "opt.bin"), dtype=np.uint8).reshape(-1, 12))
            ref.append(np.fromfile(os.path.join(d, "ref.bin"), dtype=np.uint8))
        self.dec = np.concatenate(dec)
        join = lambda parts: parts[0] if len(parts) == 1 else np.concatenate(parts)
        self.g = join(g)
        elem = join(elem)
        opt = join(opt)
        self.ref = join(ref)
        # Kept narrow: a few million decisions have a hundred million elements.
        self.elem_card = elem[:, :4].copy().view("<u4").reshape(-1).astype(np.int32)
        self.elem_group = elem[:, 4].copy()
        self.elem_inst = elem[:, 5 : 5 + ni].copy()
        del elem
        self.opt_kind = opt[:, 0].astype(np.int64)
        self.opt_src = opt[:, 1].astype(np.int64)
        self.opt_na = opt[:, 2].astype(np.int64)
        self.opt_nb = opt[:, 3].astype(np.int64)
        self.opt_nums = opt[:, 4 : 4 + nn_]
        n_elem = self.dec["n_elem"].astype(np.int64)
        n_opt = self.dec["n_opt"].astype(np.int64)
        self.elem_off = np.concatenate([[0], np.cumsum(n_elem)])
        self.opt_off = np.concatenate([[0], np.cumsum(n_opt)])
        self.ref_off = np.concatenate([[0], np.cumsum(self.opt_na + self.opt_nb)])
        assert self.elem_off[-1] == len(self.elem_card) and self.opt_off[-1] == len(opt) and self.ref_off[-1] == len(self.ref)

    def __len__(self):
        return len(self.dec)


def ranges(starts, counts):
    """The indices starts[i] .. starts[i]+counts[i], one run after another,
    and for each the i it belongs to."""
    total = int(counts.sum())
    owner = np.repeat(np.arange(len(counts)), counts)
    first = np.repeat(np.cumsum(counts) - counts, counts)
    return np.repeat(starts, counts) + (np.arange(total) - first), owner


def batch(data, idx):
    """The decisions `idx` as the tensors `Net.forward` takes."""
    idx = np.asarray(idx)
    n_elem = data.dec["n_elem"][idx].astype(np.int64)
    n_opt = data.dec["n_opt"][idx].astype(np.int64)
    e, e_dec = ranges(data.elem_off[idx], n_elem)
    o, o_dec = ranges(data.opt_off[idx], n_opt)
    e_base = np.cumsum(n_elem) - n_elem
    o_base = np.cumsum(n_opt) - n_opt
    subject = data.dec["subject"][idx].astype(np.int64)
    subject = np.where(subject == NONE, -1, subject + e_base)
    src = data.opt_src[o]
    src = np.where(src == NONE, -1, src + e_base[o_dec])
    na, nb = data.opt_na[o], data.opt_nb[o]
    r, r_opt = ranges(data.ref_off[o], na + nb)
    # Within an option its first set's elements come first.
    within = np.arange(len(r)) - np.repeat(np.cumsum(na + nb) - (na + nb), na + nb)
    second = within >= na[r_opt]
    ref_elem = data.ref[r].astype(np.int64) + e_base[o_dec[r_opt]]
    t = torch.from_numpy
    return {
        "g": t(data.g[idx]),
        "e_card": t(data.elem_card[e].astype(np.int64)),
        "e_group": t(data.elem_group[e].astype(np.int64)),
        "e_inst": t(data.elem_inst[e]),
        "e_dec": t(e_dec),
        "subject": t(subject),
        "o_kind": t(data.opt_kind[o]),
        "o_nums": t(data.opt_nums[o]),
        "o_src": t(src),
        "o_dec": t(o_dec),
        "o_base": t(o_base),
        "r_slot": t(r_opt * 2 + second),
        "r_elem": t(ref_elem),
        "n": len(idx),
    }


class Net(nn.Module):
    def __init__(self, cards, vocab, dims):
        super().__init__()
        s = cards.sizes
        self.sizes, self.dims, self.vocab, self.on = s, dims, vocab, float(cards.on)
        row = np.zeros(len(cards.names), dtype=np.int64)
        index = {n: i for i, n in enumerate(cards.names)}
        for i, name in enumerate(vocab):
            if name in index:
                row[index[name]] = i + 1
        self.register_buffer("row", torch.from_numpy(row), persistent=False)
        self.register_buffer("table", torch.from_numpy(cards.table.astype(np.float32) / self.on), persistent=False)
        self.emb = nn.Embedding(len(vocab) + 1, dims["emb"])
        self.elem = nn.Linear(s["ns"] + s["ni"] + dims["emb"], dims["elem"])
        self.h1 = nn.Linear(s["ng"] + (s["groups"] + 1) * dims["elem"], dims["hidden"])
        self.h2 = nn.Linear(dims["hidden"], dims["hidden"])
        self.value = nn.Linear(dims["hidden"], 1)
        self.opt = nn.Linear(s["nk"] + s["nn"] + 3 * dims["elem"] + dims["hidden"], dims["opt"])
        self.opt2 = nn.Linear(dims["opt"], dims["opt2"])
        self.logit = nn.Linear(dims["opt2"], 1)
        nn.init.normal_(self.emb.weight, std=0.1)
        for last in (self.value, self.logit):
            nn.init.normal_(last.weight, std=0.01)
            nn.init.zeros_(last.bias)

    def forward(self, b):
        """Per option its score; per decision the value before tanh."""
        s, d, n = self.sizes, self.dims, b["n"]
        card = b["e_card"]
        x = torch.cat([self.table[card], b["e_inst"].float() / self.on, self.emb(self.row[card])], 1)
        phi = F.relu(self.elem(x))
        pooled = torch.zeros(n * s["groups"], d["elem"]).index_add_(0, b["e_dec"] * s["groups"] + b["e_group"], phi)
        padded = torch.cat([phi, torch.zeros(1, d["elem"])])
        subject = padded[b["subject"]]
        h = F.relu(self.h1(torch.cat([b["g"].float() / self.on, pooled.view(n, -1), subject], 1)))
        h = F.relu(self.h2(h))
        value = self.value(h).squeeze(1)
        m = len(b["o_kind"])
        sets = torch.zeros(m * 2, d["elem"]).index_add_(0, b["r_slot"], phi[b["r_elem"]])
        kind = F.one_hot(b["o_kind"].clamp(max=s["nk"] - 1), s["nk"]).float()
        x = torch.cat([kind, b["o_nums"].float() / self.on, padded[b["o_src"]], sets.view(m, -1), h[b["o_dec"]]], 1)
        x = F.relu(self.opt2(F.relu(self.opt(x))))
        return self.logit(x).squeeze(1), value

    def save(self, path):
        head = dict(dims=self.dims, vocab=self.vocab, **self.sizes)
        with open(path + ".tmp", "wb") as f:
            f.write(json.dumps(head).encode() + b"\n")
            f.write(self.emb.weight.detach().numpy().astype("<f4").tobytes())
            f.write(np.zeros(self.dims["emb"], dtype="<f4").tobytes())
            for layer in (self.elem, self.h1, self.h2, self.value, self.opt, self.opt2, self.logit):
                # By input: hillsim skips inputs that are zero.
                f.write(layer.weight.detach().t().contiguous().numpy().astype("<f4").tobytes())
                f.write(layer.bias.detach().numpy().astype("<f4").tobytes())
        os.replace(path + ".tmp", path)

    @staticmethod
    def load(path, cards):
        with open(path, "rb") as f:
            head = json.loads(f.readline())
            body = np.frombuffer(f.read(), dtype="<f4")
        net = Net(cards, head["vocab"], head["dims"])
        at = 0

        def take(shape):
            nonlocal at
            size = int(np.prod(shape))
            out = torch.from_numpy(body[at : at + size].reshape(shape).copy())
            at += size
            return out

        with torch.no_grad():
            net.emb.weight.copy_(take(net.emb.weight.shape))
            take((head["dims"]["emb"],))
            for layer in (net.elem, net.h1, net.h2, net.value, net.opt, net.opt2, net.logit):
                outs, ins = layer.weight.shape
                layer.weight.copy_(take((ins, outs)).t())
                layer.bias.copy_(take((outs,)))
        assert at == len(body)
        return net


def log_probs(logits, b):
    """Log of each option's chance among its decision's options."""
    n, dec = b["n"], b["o_dec"]
    top = torch.full((n,), -1e30).scatter_reduce(0, dec, logits, "amax")
    total = torch.zeros(n).index_add_(0, dec, (logits - top[dec]).exp())
    return logits - top[dec] - total.log()[dec]


DIMS = dict(emb=16, elem=64, hidden=256, opt=128, opt2=64)


def imitate(args):
    cards = Cards(args.cards)
    data = Data(args.data, cards.sizes, len(cards.names))
    torch.manual_seed(args.seed)
    rng = np.random.default_rng(args.seed)
    net = Net.load(args.start, cards) if args.start else Net(cards, deck_cards(args.decks), {k: v * args.wide for k, v in DIMS.items()})
    dec = data.dec
    target = np.where(dec["label"] != NONE, dec["label"], dec["chosen"]).astype(np.int64)
    # Whole games are held back, a twentieth of them.
    held = dec["game"] % 20 == 7
    train, test = np.flatnonzero(~held), np.flatnonzero(held)
    print(f"{len(data)} decisions, {len(test)} held back; {sum(p.numel() for p in net.parameters())} weights", flush=True)
    opt = torch.optim.Adam(net.parameters(), lr=args.lr)
    steps = args.epochs * (len(train) // args.batch)
    if steps == 0:
        raise SystemExit(f"{len(train)} decisions are fewer than one batch of {args.batch}")
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=args.lr, total_steps=steps, pct_start=0.05)

    def losses(idx):
        b = batch(data, idx)
        logits, value = net(b)
        lp = log_probs(logits, b)
        picked = lp[b["o_base"] + torch.from_numpy(target[idx])]
        z = torch.from_numpy(dec["z"][idx].astype(np.float32))
        best = torch.full((b["n"],), -1e30).scatter_reduce(0, b["o_dec"], logits, "amax")
        same = (logits[b["o_base"] + torch.from_numpy(target[idx])] >= best).float().mean()
        return -picked.mean(), F.mse_loss(torch.tanh(value), z), same

    def check():
        net.eval()
        with torch.no_grad():
            parts = [losses(test[i : i + 8192]) for i in range(0, len(test), 8192)]
        net.train()
        return [float(np.mean([float(p[k]) for p in parts])) for k in range(3)]

    step, start = 0, time.time()
    for epoch in range(args.epochs):
        order = rng.permutation(train)
        for i in range(0, len(order) - args.batch + 1, args.batch):
            policy, value, _ = losses(np.sort(order[i : i + args.batch]))
            opt.zero_grad()
            (policy + 0.5 * value).backward()
            nn.utils.clip_grad_norm_(net.parameters(), 5.0)
            opt.step()
            sched.step()
            step += 1
            if step % 200 == 0:
                print(f"step {step}/{steps} policy {policy.item():.4f} value {value.item():.4f} {time.time() - start:.0f}s", flush=True)
        p, v, same = check()
        print(f"epoch {epoch + 1}: held-back policy loss {p:.4f}, value error {v:.4f}, same choice {same * 100:.1f}%", flush=True)
        net.save(args.out)
    print(f"wrote {args.out}")


def advantages(dec, lam):
    """For each decision, how much better the game went than the value at
    that decision said (GAE with no discount; the only reward is the
    result), and the value to aim for."""
    adv = np.zeros(len(dec), dtype=np.float32)
    key = dec["game"].astype(np.int64) * 2 + dec["seat"]
    order = np.argsort(key, kind="stable")
    cuts = np.flatnonzero(np.diff(key[order])) + 1
    for run in np.split(order, cuts):
        v = dec["value"][run]
        nxt = np.append(v[1:], np.float32(dec["z"][run[-1]]))
        delta = nxt - v
        acc = 0.0
        out = np.empty(len(run), dtype=np.float32)
        for t in range(len(run) - 1, -1, -1):
            acc = delta[t] + lam * acc
            out[t] = acc
        adv[run] = out
    return adv, adv + dec["value"]


def ppo_update(net, opt, data, args, rng):
    dec = data.dec
    use = np.flatnonzero((dec["flags"] & 1 == 1) & np.isfinite(dec["logp"]))
    adv, target = advantages(dec, args.lam)
    a = adv[use]
    adv = (adv - a.mean()) / (a.std() + 1e-6)
    stats = []
    for _ in range(args.epochs):
        order = rng.permutation(use)
        for i in range(0, len(order), args.batch):
            idx = np.sort(order[i : i + args.batch])
            if len(idx) < args.batch // 4:
                continue
            b = batch(data, idx)
            logits, value = net(b)
            lp = log_probs(logits, b)
            new = lp[b["o_base"] + torch.from_numpy(dec["chosen"][idx].astype(np.int64))]
            old = torch.from_numpy(dec["logp"][idx])
            ratio = (new - old).exp()
            ad = torch.from_numpy(adv[idx])
            policy = -torch.min(ratio * ad, ratio.clamp(1 - args.clip, 1 + args.clip) * ad).mean()
            entropy = -torch.zeros(b["n"]).index_add_(0, b["o_dec"], lp.exp() * lp).mean()
            vloss = F.mse_loss(torch.tanh(value), torch.from_numpy(target[idx]).clamp(-1, 1))
            loss = policy + args.value_weight * vloss - args.entropy * entropy
            # Where a pilot was asked what it would have done, also move
            # towards its answer.
            labelled = torch.from_numpy(dec["label"][idx] != NONE)
            if args.label_weight > 0 and bool(labelled.any()):
                at = b["o_base"] + torch.from_numpy(np.where(dec["label"][idx] != NONE, dec["label"][idx], 0).astype(np.int64))
                loss = loss - args.label_weight * lp[at][labelled].mean()
            if not torch.isfinite(loss):
                raise SystemExit("the loss is not a number; the weights of the last round are kept")
            opt.zero_grad()
            loss.backward()
            nn.utils.clip_grad_norm_(net.parameters(), 1.0)
            opt.step()
            stats.append((policy.item(), vloss.item(), entropy.item(), (old - new).mean().item()))
    if not stats:
        raise SystemExit("too few decisions for one batch")
    return np.mean(stats, axis=0)


def selfplay(args):
    if args.threads:
        torch.set_num_threads(args.threads)
    cards = Cards(args.cards)
    torch.manual_seed(args.seed)
    rng = np.random.default_rng(args.seed)
    os.makedirs(args.work, exist_ok=True)
    os.makedirs(args.keep, exist_ok=True)
    state_path = os.path.join(args.keep, "state.pt")
    current = os.path.join(args.work, "current.bin")
    if os.path.exists(state_path):
        state = torch.load(state_path, weights_only=False)
        net = Net(cards, state["vocab"], state["dims"])
        net.load_state_dict(state["net"])
        it, past = state["iteration"], state["past"]
    else:
        net = Net.load(args.start, cards)
        it, past = 0, []
    opt = torch.optim.Adam(net.parameters(), lr=args.lr)
    if os.path.exists(state_path) and "opt" in state:
        opt.load_state_dict(state["opt"])
        for group in opt.param_groups:
            group["lr"] = args.lr
    stop = time.time() + args.minutes * 60
    log = open(os.path.join(args.keep, "log.jsonl"), "a")
    while time.time() < stop and it < args.iterations:
        it += 1
        t0 = time.time()
        net.save(current)
        against = [f"self={args.self_weight}"]
        # Earlier versions of itself, so that it doesn't forget how to beat them.
        for p in rng.choice(past, size=min(2, len(past)), replace=False) if past else []:
            against.append(f"net-sample:{p}={args.past_weight}")
        against += args.against
        out = os.path.join(args.work, "games")
        shutil.rmtree(out, ignore_errors=True)
        cmd = [args.hillsim, "selfplay", *args.decks, "--learner", f"net-sample:{current}", "--games", str(args.games), "--seed", str(args.seed * 100000 + it), "--cap", str(args.cap), "--out", out]
        if args.threads:
            cmd += ["--threads", str(args.threads)]
        for a in against:
            cmd += ["--against", a]
        if args.label:
            cmd += ["--label", args.label.replace("CURRENT", current)]
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)
        t1 = time.time()
        with open(os.path.join(out, "meta.json")) as f:
            meta = json.load(f)
        data = Data([out], cards.sizes, len(cards.names))
        stats = ppo_update(net, opt, data, args, rng)
        results = {}
        for r in meta["results"]:
            if r["pilot"] != "self":
                who = "past" if r["pilot"].startswith("net") else r["pilot"]
                cell = results.setdefault(f'{r["deck"]} vs {r["against"]} ({who})', [0, 0])
                cell[0] += r["wins"]
                cell[1] += r["games"]
        line = dict(iteration=it, decisions=len(data), play_s=round(t1 - t0, 1), fit_s=round(time.time() - t1, 1), policy=float(stats[0]), value=float(stats[1]), entropy=float(stats[2]), moved=float(stats[3]), unfinished=sum(r["unfinished"] for r in meta["results"]), results=results)
        log.write(json.dumps(line) + "\n")
        log.flush()
        print(json.dumps(line), flush=True)
        if it % args.every == 0:
            kept = os.path.join(args.keep, f"net-{it:04d}.bin")
            net.save(kept)
            past.append(kept)
        net.save(os.path.join(args.keep, "latest.bin"))
        torch.save(dict(net=net.state_dict(), opt=opt.state_dict(), iteration=it, past=past, vocab=net.vocab, dims=net.dims), state_path + ".tmp")
        os.replace(state_path + ".tmp", state_path)


def parity(args):
    cards = Cards(args.cards)
    net = Net.load(args.weights, cards)
    data = Data([args.data], cards.sizes, len(cards.names))
    count = min(200, len(data))
    b = batch(data, np.arange(count))
    with torch.no_grad():
        logits, value = net(b)
    value = torch.tanh(value)
    at = 0
    for i in range(count):
        n = int(data.dec["n_opt"][i])
        print(i, f"{float(value[i]):.4f}", *[f"{float(x):.4f}" for x in logits[at : at + n]])
        at += n


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    a = sub.add_parser("imitate")
    a.add_argument("--data", nargs="+", required=True)
    a.add_argument("--cards", required=True)
    a.add_argument("--decks", nargs="+", default=[])
    a.add_argument("--start")
    a.add_argument("--wide", type=int, default=1, help="every layer this many times the usual width")
    a.add_argument("--out", required=True)
    a.add_argument("--epochs", type=int, default=4)
    a.add_argument("--batch", type=int, default=2048)
    a.add_argument("--lr", type=float, default=2e-3)
    a.add_argument("--seed", type=int, default=1)
    a.set_defaults(run=imitate)
    a = sub.add_parser("selfplay")
    a.add_argument("--hillsim", required=True)
    a.add_argument("--start")
    a.add_argument("--cards", required=True)
    a.add_argument("--decks", nargs="+", required=True)
    a.add_argument("--work", required=True, help="scratch directory for the games of one round")
    a.add_argument("--keep", required=True, help="where weights, state and the log are kept")
    a.add_argument("--against", nargs="*", default=["skilled-fast=1", "skilled=1"], help="fixed pilots to play, as PILOT=WEIGHT")
    a.add_argument("--self-weight", type=int, default=6)
    a.add_argument("--past-weight", type=int, default=1)
    a.add_argument("--games", type=int, default=2000)
    a.add_argument("--iterations", type=int, default=100000)
    a.add_argument("--minutes", type=float, default=60)
    a.add_argument("--threads", type=int, help="cores for the games and the fit (default: all)")
    a.add_argument("--cap", type=int, default=2500, help="decisions after which a game is left unfinished")
    a.add_argument("--every", type=int, default=10, help="keep the weights of every Nth round")
    a.add_argument("--epochs", type=int, default=2)
    a.add_argument("--batch", type=int, default=4096)
    a.add_argument("--lr", type=float, default=2e-4)
    a.add_argument("--lam", type=float, default=0.97)
    a.add_argument("--clip", type=float, default=0.2)
    a.add_argument("--entropy", type=float, default=0.003)
    a.add_argument("--value-weight", type=float, default=0.5)
    a.add_argument("--label", help="a pilot asked at every decision what it would do, which the network is also moved towards; CURRENT in the name is the weights of the round (net-look:CURRENT: its own lookahead)")
    a.add_argument("--label-weight", type=float, default=1.0)
    a.add_argument("--seed", type=int, default=1)
    a.set_defaults(run=selfplay)
    a = sub.add_parser("parity")
    a.add_argument("--weights", required=True)
    a.add_argument("--data", required=True)
    a.add_argument("--cards", required=True)
    a.set_defaults(run=parity)
    args = ap.parse_args()
    args.run(args)


if __name__ == "__main__":
    sys.exit(main())
