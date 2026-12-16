# Search services for agents: which one to connect

Read on 16 December 2026 from each company's own pages (linked). Nobody signed up and no search was made with any of them, so how good their results are is **not tested**. The terms are summarised, not legal advice.

Why: on the connection we tested, none of the six web engines MultiZone reads for free gives a program usable results any more, and a real browser got refused too (0 of 7). Wikipedia still works. Anything beyond an encyclopedia needs one of these, or a SearXNG server.

All four below have a hosted MCP server, reached by its web address, so they should work on a phone by itself once the phone's hosted-server work is in.

| | Free each month | Card needed | After that | MCP server address and key |
|---|---|---|---|---|
| **[Exa](https://exa.ai/pricing)** | $10 of credit: about 1,400 ordinary searches ($7 per 1,000) or 2,500 "Lite" ($4) | No | The same prices: $4 to $7 per 1,000 | [`https://mcp.exa.ai/mcp`](https://docs.exa.ai/reference/exa-mcp), header `x-api-key`. Also works **with no key**, at a free rate it doesn't state |
| **[Tavily](https://www.tavily.com/pricing)** | 1,000 credits: [1,000 basic or 500 advanced searches](https://docs.tavily.com/documentation/api-credits) | No | $8 per 1,000 basic, or $30 a month for 4,000 | [`https://mcp.tavily.com/mcp/`](https://docs.tavily.com/documentation/mcp), `Authorization` header (its format isn't given), or the key in the address |
| **[Firecrawl](https://www.firecrawl.dev/pricing)** | 1,000 credits: [500 searches](https://docs.firecrawl.dev/features/search) of up to 10 results | No | A plan from $19 a month | [`https://mcp.firecrawl.dev/v2/mcp`](https://docs.firecrawl.dev/mcp-server), bearer header. Also with no key, within daily limits it doesn't state |
| **[Linkup](https://docs.linkup.so/pages/documentation/development/pricing)** | $20 of credit (about 4,000), but for sign-ups with a **work email**; topped up for "eligible" accounts | Not said | $5 per 1,000 | [`https://mcp.linkup.so/mcp`](https://docs.linkup.so/pages/integrations/mcp/mcp), `Authorization: Bearer` |
| **[Brave](https://api-dashboard.search.brave.com/documentation/pricing)** | $5 of credit: 1,000 searches | **Yes** | $5 per 1,000 | None hosted: [you run it yourself](https://github.com/brave/brave-search-mcp-server), so no phone |

## What the terms say about use in an app

The safe shape is the same for all: each person connects **their own** account and key. MultiZone must not ship or share one.

- **Exa** ([terms](https://exa.ai/assets/Exa_Labs_Terms_of_Service.pdf), no date shown): you may use the API as its documentation describes. No reselling, no building a competing product, and no copying or publishing what you get from it except as allowed. It may keep and reuse your searches.
- **Tavily** ([terms](https://www.tavily.com/terms), 4 May 2026): use inside your own application is allowed, for your "internal business purposes". Keys may not be shared. It may use what you search for to train models.
- **Firecrawl** ([terms](https://www.firecrawl.dev/terms-of-service), 7 October 2026): commercial use only as it expressly authorises; credentials are confidential.
- **Brave** ([terms](https://api-dashboard.search.brave.com/terms-of-service), 1 September 2026): use in your own application is allowed, but results may not be stored beyond what's needed to run it. MultiZone saves chats, so that would need asking.
- **Linkup**: its terms were not found at the two addresses tried, so not read.

## Pick: Exa

The most free searches without a card or a work email, the lowest price after that, a key header that is clearly documented, and it can be tried with no account at all, so you can see the results before deciding. Tavily is the second choice: fewer free searches, but its terms speak more plainly about use inside an app.

Two things to know first: your searches go to the company and it may keep them, and the 1,400 is our sum from its ordinary price; its page doesn't say which price its MCP search tool is charged at.

To try it: Settings, MCP servers, add `https://mcp.exa.ai/mcp`, then tick its search tool in the zone.

## SearXNG

Free and open source, and since 16 December its address can be set in Settings, Runs, Web search. It asks the ordinary engines for you, so one run **at home** can be refused by the same engines for the same reason. One on a rented server is a monthly cost and may be refused as well; not tested.
