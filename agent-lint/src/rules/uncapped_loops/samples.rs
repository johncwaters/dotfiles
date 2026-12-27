use crate::language::Language::{Python, Rust, Tsx, TypeScript};
use crate::rule::{Passing, Rewrite};

pub const REWRITES: &[Rewrite] = &[
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "do {\n  const page = await client.listOrders({ cursor });\n  orders.push(...page.orders);\n  cursor = page.nextCursor;\n} while (cursor);",
        write: "for (let pageCount = 0; pageCount < MAX_PAGES; pageCount += 1) {\n  const page = await client.listOrders({ cursor });\n  orders.push(...page.orders);\n  if (!page.nextCursor) return orders;\n  cursor = page.nextCursor;\n}\nthrow new Error(`more than ${MAX_PAGES} pages of orders`);",
    },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "while (!isSent) {\n  try {\n    await send(order);\n    isSent = true;\n  } catch (error) {\n    report(error);\n  }\n}",
        write: "for (let attempt = 0; attempt < MAX_ATTEMPTS && !isSent; attempt += 1) {\n  try {\n    await send(order);\n    isSent = true;\n  } catch (error) {\n    report(error);\n  }\n}",
    },
    Rewrite {
        languages: &[Python],
        refused: "while cursor:\n    page = client.list_orders(cursor=cursor)\n    orders.extend(page.orders)\n    cursor = page.next_cursor",
        write: "def load_orders(start_cursor: str | None) -> list[Order]:\n    cursor = start_cursor\n    orders: list[Order] = []\n    for _ in range(MAX_PAGES):\n        page = client.list_orders(cursor=cursor)\n        orders.extend(page.orders)\n        cursor = page.next_cursor\n        if not cursor:\n            return orders\n    raise TooManyPages(MAX_PAGES)",
    },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "const isBusy = (reply) => reply.status === 429;\nwhile (isBusy(reply)) {\n  reply = await send(order);\n}",
        write: "const isBusy = (reply) => reply.status === 429;\nfor (let attempt = 0; attempt < MAX_ATTEMPTS && isBusy(reply); attempt += 1) {\n  reply = await send(order);\n}",
    },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "function isMissing(value) {\n  return value === undefined || value === null;\n}\nwhile (!isMissing(page.nextCursor)) {\n  page = await client.listOrders(page.nextCursor);\n}",
        write: "function isMissing(value) {\n  return value === undefined || value === null;\n}\nfor (let pageCount = 0; pageCount < MAX_PAGES && !isMissing(page.nextCursor); pageCount += 1) {\n  page = await client.listOrders(page.nextCursor);\n}",
    },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "const isMissing = (reply) => reply === null;\nwhile (isMissing(reply)) {\n  try {\n    reply = await send(order);\n  } catch (error) {\n    report(error);\n  }\n}",
        write: "const isMissing = (reply) => reply === null;\nfor (let attempt = 0; attempt < MAX_ATTEMPTS && isMissing(reply); attempt += 1) {\n  try {\n    reply = await send(order);\n  } catch (error) {\n    report(error);\n  }\n}",
    },
    Rewrite {
        languages: &[Python],
        refused: "def is_busy(response: Response) -> bool:\n    return response.status_code == 429\n\nwhile is_busy(reply):\n    reply = client.get(url)",
        write: "def is_busy(response: Response) -> bool:\n    return response.status_code == 429\n\nfor _ in range(MAX_ATTEMPTS):\n    reply = client.get(url)\n    if not is_busy(reply):\n        break",
    },
    Rewrite {
        languages: &[Python],
        refused: "while reply.status_code == 429:\n    sleep(reply.retry_after)\n    reply = printer.send(label)",
        write: "def send_label(label: Label) -> Reply:\n    for _ in range(MAX_ATTEMPTS):\n        reply = printer.send(label)\n        if reply.status_code != 429:\n            return reply\n        sleep(reply.retry_after)\n    raise PrinterBusy(MAX_ATTEMPTS)",
    },
    Rewrite {
        languages: &[Rust],
        refused: "while let Some(from) = cursor {\n    let page = client.list_orders(&from).await?;\n    orders.extend(page.orders);\n    cursor = page.next_cursor;\n}",
        write: "for _ in 0..MAX_PAGES {\n    let page = client.list_orders(&cursor).await?;\n    orders.extend(page.orders);\n    let Some(next_cursor) = page.next_cursor else {\n        return Ok(orders);\n    };\n    cursor = next_cursor;\n}\nreturn Err(TooManyPages);",
    },
    Rewrite {
        languages: &[TypeScript, Tsx],
        refused: "while (this.cursor) {\n  const page = await this.client.listOrders(this.cursor);\n  this.cursor = page.nextCursor;\n}",
        write: "for (let pageCount = 0; this.cursor && pageCount < MAX_PAGES; pageCount += 1) {\n  const page = await this.client.listOrders(this.cursor);\n  this.cursor = page.nextCursor;\n}",
    },
    Rewrite {
        languages: &[Python],
        refused: "while not is_sent:\n    for host in hosts:\n        try:\n            send(host)\n            is_sent = True\n        except OSError as error:\n            report(error)",
        write: "def send_to_hosts(hosts: list[str]) -> Reply:\n    for _ in range(MAX_ATTEMPTS):\n        for host in hosts:\n            try:\n                return send(host)\n            except OSError as error:\n                report(error)\n    raise NotSent(hosts)",
    },
];

pub const PASSING: &[Passing] = &[
    Passing {
        languages: &[TypeScript, Tsx],
        code: "while (cursor && pageCount < MAX_PAGES) {\n  const page = await client.listOrders({ cursor });\n  cursor = page.nextCursor;\n  pageCount += 1;\n}",
    },
    Passing {
        languages: &[TypeScript, Tsx],
        code: "do {\n  const page = await client.listOrders({ cursor });\n  cursor = page.nextCursor;\n  pageCount += 1;\n  if (pageCount > MAX_PAGES) throw new Error(\"too many pages\");\n} while (cursor);",
    },
    Passing { languages: &[TypeScript, Tsx], code: "while (waiting.length > 0) {\n  const order = waiting.pop();\n  const lines = await linesOf(order);\n  waiting.push(...lines);\n}" },
    Passing { languages: &[TypeScript, Tsx], code: "let chunk = await reader.read();\nwhile (!chunk.done) {\n  write(chunk.value);\n  chunk = await reader.read();\n}" },
    Passing { languages: &[TypeScript, Tsx], code: "while (folder !== root) {\n  folder = parentOf(folder);\n}" },
    Passing {
        languages: &[TypeScript, Tsx],
        code: "const isBusy = (reply) => reply.status === 429;\nwhile (isBusy(reply)) {\n  attempt += 1;\n  if (attempt > MAX_ATTEMPTS) throw new Error(\"busy\");\n  reply = await send(order);\n}",
    },
    Passing {
        languages: &[TypeScript, Tsx],
        code: "const shouldRetry = (reply, attempt) => reply.status === 429 && attempt < 5;\nwhile (shouldRetry(reply, attempt)) {\n  attempt += 1;\n  reply = await send(order);\n}",
    },
    Passing { languages: &[TypeScript, Tsx], code: "const hasOrders = (orders) => orders.length > 0;\nwhile (hasOrders(waiting)) {\n  await send(waiting[0]);\n  waiting = waiting.slice(1);\n}" },
    Passing { languages: &[Python], code: "def is_missing(node):\n    return node is None\n\nwhile not is_missing(node):\n    names.append(node.name)\n    node = parent_of(node)" },
    Passing { languages: &[Python], code: "while reply.status_code == 429:\n    sleep(next(delays))\n    reply = printer.send(label)" },
    Passing { languages: &[Python], code: "while node.status == \"open\":\n    node = parent_of(node)" },
    Passing { languages: &[Python], code: "while folder is not None:\n    folder = await parent_of(folder)" },
    Passing { languages: &[Python], code: "while node:\n    names.append(node.name)\n    node = parent_of(node)" },
    Passing { languages: &[Rust], code: "while let Some(order) = waiting.pop() {\n    send(order).await?;\n}" },
    Passing {
        languages: &[TypeScript, Tsx],
        code: "process.on('SIGTERM', () => {\n  isStopping = true;\n});\nwhile (!isStopping) {\n  try {\n    await serve(connection);\n    isStopping = connection.isClosed;\n  } catch (error) {\n    report(error);\n  }\n}",
    },
    Passing { languages: &[TypeScript, Tsx], code: "let match = text.indexOf(word);\nwhile (match !== -1) {\n  match = text.indexOf(word, match + 1);\n}" },
    Passing { languages: &[TypeScript, Tsx], code: "while (nextPage) {\n  nextPage = splitPage(nextPage).next;\n}" },
    Passing { languages: &[TypeScript, Tsx], code: "while (orders.length < MAX_ORDERS) {\n  const page = await client.listOrders({ cursor });\n  orders = [...orders, ...page.orders];\n}" },
    Passing {
        languages: &[Python],
        code: "def stop():\n    global is_stopping\n    is_stopping = True\n\n\nwhile not is_stopping:\n    try:\n        serve()\n        is_stopping = is_closed()\n    except OSError as error:\n        report(error)",
    },
    Passing { languages: &[Python], code: "event = await anext(events, None)\nwhile event is not None:\n    show(event)\n    event = await anext(events, None)" },
    Passing { languages: &[Rust], code: "let mut row = rows.try_next().await?;\nwhile row.is_some() {\n    show(row);\n    row = rows.try_next().await?;\n}" },
];
