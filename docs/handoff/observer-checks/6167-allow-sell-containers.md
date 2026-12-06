# Which containers does a merchant sell from besides its merchant container?

Priority: P2
Needs: Gun Runners' Arsenal installed (for 1 and 2); any save near the vendors named; screenshots of the barter lists.
Spec: #6167; docs/spec-notes/barter-menu.md §5.2

NVForever now: a merchant's barter list also holds the goods of every container in the merchant's cell owned by the merchant (its base or reference) or by one of its factions with the Allow Sell flag; bought from the merchant container first, then from those (`menu::model::owned_stock`) [hypothesis]. Before, it sold only from the merchant container, so Gun Runners' Arsenal's items were never on sale [observed: player report R-6UF8JK2K].

In the original:

1. With Gun Runners' Arsenal, open barter with the Gun Runners' Vendortron. Are GRA weapons and mods listed (they are only in `NVDLC05VendorContainerGunRunnersREF` 0x010009F0, owned by `NVDLC05VendortronFaction`)?
2. The same with Mick (Mick & Ralph's): GRA items from `NVDLC05VendorContainerMickAndRalphREF`, owned by `VFSMick`?
3. Without any DLC: in a shop whose keeper owns other containers in the same cell (for example a locker or shelf container owned by Chet in the Goodsprings General Store), are their contents in the keeper's barter list?
4. Console `prid <a container owned by the vendor>`, `moveto player` in another cell (or move the player and the container apart into different cells): is its content still listed?

Report for each: which items the barter list shows, and from which container a bought item disappears.
