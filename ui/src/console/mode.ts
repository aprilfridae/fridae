/** Whether this is a server's own page. A headless fridae's address opens it (/console), with the app beside it at /chat;
 *  both are the same files. */
export const onConsole = typeof location !== "undefined" && location.pathname === "/console";
export const thisComputer = onConsole ? "This server" : "This computer";
