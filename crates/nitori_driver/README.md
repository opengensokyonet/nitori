# nitori_driver

A driver for the state of one connection, or of another protocol's
connection: a tree of nodes the code that uses it declares, the calls it
runs at the nodes by priority, and what it lends them. It is experimental
and builds without the standard library, with `alloc`, when its default
`std` feature is off; it needs the nightly toolchain the repository pins.
The `std` feature turns on `nitori_call`'s, whose call slots are then
`Send`: a driver is `Send` when what it holds is, the components, calls,
requests and keys, the clock and the parts' arguments.

This crate gives the mechanism without protocol meaning; the code that
uses it declares its structure, its parts, their components and calls,
and what each kind of node can be asked.

- `structure`: node kinds declare their children with `SlotVec<Key, Kind>`
  for keyed children and `AtMostOne<Kind>` for an optional child. Each kind
  also declares what a new node starts from, why it ends, and the request it
  handles. A kind is at one place of the structure only. A `part!`
  declaration lists its construction arguments and the components, calls
  and reactions it adds at each kind. Key addresses follow from the kinds
  alone.
- `need`: a callback's needs declare the shape of its borrowed inputs.
  A callback can take a scalar, a canonical list or a named structure.
  `#[export_needs]` lets a composition match a declared component type
  along the node's chain of ancestors. Use `FromPart<P, N>` to select a
  component contributed by part `P`. Use `Under` to borrow from a subtree,
  `At` to select a lend point, and `SequentialNeeds` to borrow overlapping
  fields in separate steps.
  Some combinations of `Under` and `At` with each other and with
  exclusive borrows are rejected when the composition is expanded, with
  an error that names the form; the rustdoc of `Under` and `At` gives
  typical examples.
- `component`: a `Build` runs when the node is added. An ordinary
  component list builds each component in order. A share can also list
  `Constructors<List![One<A>, Group<B>]>` to run single and grouped
  builds. A group returns a list whose members enter the share as
  independent components. Each `Component` declares its `wake` and
  `end` needs. A constructor gets its part's arguments and can find
  another part's with `part_args`.
- `capability` and `react`: capabilities put together from needs, or
  contributed by the parts, each part's contribution to a family listed
  in the part or in the composition; reaction points that the other parts react
  to where an action happens. A deferred point's reactions run once at the
  end of the driver's step for each node it was recorded at (`Defer`),
  before the step's requests. The driver's `NodeStarted` and `NodeEnding`
  both collect reactions from the node's own kind and its ancestors.
  When a node ends, its reactions run, then its components end and the
  node is removed from the tree. Its components and calls are dropped
  after the entry it ended in: by the caller that takes them
  (`Driver::take_ended`), or as the next entry begins.
  `Driver::end` ends the whole tree from outside and leaves it to take;
  dropping the driver ends and drops it.
- `call`: kinds of calls (`CallKind`, written with `nitori_call`'s
  `#[call]`). A call sets the priority its standard waker wakes it at
  and uses `settle` to wait for the requests it submitted.
  A composition (`composition!`) names a root kind, the parts, a
  clock, a priority type and the views of its node kinds. The composition
  checks the loans for calls, components, constructors, handlers and
  reactions. External operations access components through `ViewField<T>`
  or take several at once with `view.into_fields::<List![A, B]>()`. Use
  `parent` to reach an ancestor's view explicitly.
- `request`: a request names its node by key address; the node's kind
  names its handler (`HandleRequest`), which gets an edit handle
  (`Edit`) that adds, ends, replaces and moves nodes in the node's own
  subtree and lends the handler's needs at the node. When the address has
  no live node, or the driver is dropped or told to end, the handler
  receives the address, request and reason through `undelivered`. New calls first run
  at the priority of the current item, or at the initial priority passed to
  `Driver::new` during an external operation. Use `add_at` or `replace_at`
  to give the new calls another priority. Addition and replacement report
  when the process-wide node serials are exhausted. A refused replacement
  keeps the old child and its subtree.
- `driver`: `Driver::new` builds the root and panics if no node serials remain.
  The driver is a future that handles what was woken, the highest priority
  first, until the root ended. After each lending it handles the requests put in, in order,
  before anything else runs. A poll gives way after 128 ready items by
  default. A composition can use `budget [Type]` to decide between items
  using the next priority, the clock and the work already done.
  A composition can also declare `service [Type]` for calls that need
  a synchronous answer during a loan. `Driver::poll_with` borrows a
  responder for one poll. Ordinary polls use the composition's service.
  The call resumes in the same loan to take the answer or recover an
  unanswered input. These immediate resumptions must finish in a finite
  number of steps and together count as one scheduled item.
  `Driver::operate` borrows the selected node's view, which provides its
  components, clock, wake and request boxes, and component wakers. Use
  `parent` to reach an ancestor's view. `Driver::operate_named` gives
  access to the methods declared in `composition!`'s `scoped` block.
  Code generic over the composition can use `Driver::lend` at a key address
  with a `Lend<K, Needs>` bound for the supported need expressions.
  Dropping the driver ends every node, the nodes below first; after a
  panic through it, no component's operation runs again.
- `id`: the type-level numbers (`#[derive(Numbered)]`) of components,
  node kinds, parts and families of contributed capabilities, used to find shares, contributions and arguments.
  The composition checks that every part has one.

The crate re-exports `nitori_hetero` for canonical lists, sums and positions.
