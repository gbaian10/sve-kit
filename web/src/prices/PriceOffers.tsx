import { ExternalLink } from "lucide-react"

import { cn } from "../components/ui/cn"
import { offerStale } from "./compare"
import { usePriceCopy, variantLabel } from "./copy"
import { type Offer, type PriceIndex, type Shop, shopEntry, type Shops } from "./data"
import { shopLink } from "./links"

export function ShopLink({
  offer,
  shop,
  cardNo,
}: {
  readonly offer: Offer
  readonly shop: Shop
  readonly cardNo: string
}) {
  const { t } = usePriceCopy()
  const href = shopLink(offer, shop, cardNo)
  return href === undefined ? null : (
    <a
      href={href}
      target="_blank"
      rel="noopener noreferrer"
      aria-label={t.visit + " · " + shop.name}
      className="inline-flex min-h-8 items-center gap-1.5 text-13 text-accent-text hover:underline"
    >
      {t.visit}
      <ExternalLink aria-hidden="true" className="size-3.5" />
    </a>
  )
}

export function PriceOffers({
  offers,
  shops,
  index,
  now,
  cardNo,
  variants = false,
}: {
  readonly offers: readonly Offer[]
  readonly shops: Shops
  readonly index: PriceIndex
  readonly now: number
  readonly cardNo: string
  readonly variants?: boolean
}) {
  const { t, yen, confirmed } = usePriceCopy()
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-13">
        <caption className="sr-only">{variants ? t.other : t.title}</caption>
        <thead>
          <tr className="text-left text-12 text-text-3">
            <th scope="col" className="py-1 pr-2 font-normal">
              {t.shop}
            </th>
            <th scope="col" className="py-1 pr-2 font-normal">
              {t.shopCondition}
            </th>
            <th scope="col" className="py-1 pr-2 text-right font-normal">
              {t.price}
            </th>
            <th scope="col" className="py-1 pr-2 text-right font-normal">
              {t.stock}
            </th>
            <th scope="col" className="py-1 text-right font-normal">
              {t.confirmed} <span className="block">{t.timezone}</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {offers
            .toSorted(
              (a, b) =>
                Number(a.price === null) - Number(b.price === null) ||
                (a.price ?? 0) - (b.price ?? 0),
            )
            .map((offer) => {
              const shop = shopEntry(shops, offer.shop)
              if (shop === undefined) return null
              const price =
                offer.price === null
                  ? offer.available
                    ? t.pricePending
                    : t.soldOut
                  : yen(offer.price)
              const stale = offerStale(offer, now, index)
              const status = shopEntry(index.shop_status, offer.shop)?.status
              const stock =
                offer.stock === null ||
                shop.stock_note === "none" ||
                offer.stock_precision === "none"
                  ? t.inStock
                  : String(offer.stock) +
                    (shop.stock_note === "lower_bound" || offer.stock_precision === "lower_bound"
                      ? "+"
                      : "")
              return (
                <tr
                  key={offer.listing_id}
                  className={cn(
                    "border-t border-border align-top",
                    !offer.available && "text-text-3",
                  )}
                >
                  <th scope="row" className="py-2 pr-2 text-left font-medium">
                    {shop.name}
                    <div>
                      <ShopLink offer={offer} shop={shop} cardNo={cardNo} />
                    </div>
                  </th>
                  <td className="py-2 pr-2 text-12 text-text-2">
                    {variants && (
                      <div className="font-semibold">{variantLabel(offer.variant ?? "", t)}</div>
                    )}
                    {offer.condition_native || "—"}
                  </td>
                  <td className="py-2 pr-2 text-right tabular-nums">{price}</td>
                  <td className="py-2 pr-2 text-right tabular-nums">
                    {offer.available ? stock : t.soldOut}
                  </td>
                  <td className="py-2 text-right text-12 text-text-3">
                    {confirmed(offer.confirmed_at)}
                    {(stale || status === "stale") && <div className="text-warning">{t.stale}</div>}
                    {status === "paused" && <div>{t.paused}</div>}
                  </td>
                </tr>
              )
            })}
        </tbody>
      </table>
    </div>
  )
}
