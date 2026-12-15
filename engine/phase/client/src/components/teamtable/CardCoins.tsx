import type { AbilityCoin, Coin } from "./cardStates.ts";

/** `below` word chips sit above the coins (a Class's level). */
export function CoinStack({ coins, below = 0 }: { coins: readonly Coin[]; below?: number }) {
  if (coins.length === 0) return null;
  return (
    <span className="tt-coins" style={below > 0 ? { top: 16 + below * 22 } : undefined}>
      {coins.map((coin) => (
        <span key={coin.key} className={`tt-coin tt-coin-${coin.kind}`} title={coin.title}>
          {coin.icon && <i className={`ms ${coin.icon}`} />}
          {coin.text}
          {coin.count > 1 && <b>{coin.count}</b>}
        </span>
      ))}
    </span>
  );
}

export function AbilityStack({ coins }: { coins: readonly AbilityCoin[] }) {
  if (coins.length === 0) return null;
  return (
    <span className="tt-abil">
      {coins.map((coin) => (
        <span
          key={coin.key}
          className={["tt-abc", coin.text && coin.icon ? "tt-abc-cost" : "", coin.brief ? "tt-brief" : ""].filter(Boolean).join(" ")}
          title={coin.title}
        >
          {coin.icon && <i className={`ms ${coin.icon}`} />}
          {coin.text}
        </span>
      ))}
    </span>
  );
}
