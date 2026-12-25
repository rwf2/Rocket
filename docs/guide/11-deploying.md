+++
summary = "how to deploy a Rocket application to production"
+++

# Deploying

This section describes deploying Rocket applications to production. It provides
a general overview as well as concrete, reusable examples for common deployment
scenarios including [self-managed deployments], [containerization], and
[fully-managed deployments].

! note: Rocket does not endorse or prefer any particular tools or services.

  Rocket does not endorse or prefer any specific tools or services mentioned in
  this guide. They are mentioned in exposition only. Rocket is agnostic to its
  deployment environment.

[containerization]: #containerization
[self-managed deployments]: #self-managed
[fully-managed deployments]: #fully-managed

## Overview

For any deployment, it's important to keep in mind:

  1. **Configuration**

     Minimally, Rocket will need to be configured to listen on the correct
     **port** and **address**, typically port `80` or `8080` and address
     `0.0.0.0`. Your deployment environment may have different requirements.
     Recall that by default, you can set the address and port via the
     environment variables `ROCKET_ADDRESS` and `ROCKET_PORT` as well as through
     [many other means](../configuration).

  2. **Asset Bundling**

     If your application serves assets or leverages templates, you may need to
     bundle those assets with your application binary. For example, if you serve
     static assets from the `./static` directory and enable templates, you'll
     need to ensure that those directories are present and **in the current
     working directory** that your application binary starts in.

     ```rust
     # #[macro_use] extern crate rocket;

     use rocket::fs::FileServer;
     use rocket_dyn_templates::Templating;

     #[launch]
     fn rocket() -> _ {
         rocket::build()
             .mount("/", FileServer::from("./static"))
             .attach(Templating::new())
     }
     ```

     For the application above, assuming the `template_dir` configuration
     parameter hasn't been changed, you'll need to ensure that the `static` and
     `templates` directories are placed in the current working directory that
     the application will start in. Otherwise, Rocket will refuse to launch.

  3. **Load Balancing**

     Rocket does not yet have robust support for [DDoS mitigation]. For
     instance, while Rocket limits the _size_ of a file upload, it places no
     limit on how _long_ a client can take to upload a file or how many
     connections a single client can establish.

     As such, we recommend placing Rocket behind a load balancer or reverse
     proxy such as HAProxy or NGINX. If you're deploying to a managed
     environment, this may already be done for you. In either case, ensure
     that the proxy limits the number of concurrent connections as well as
     the time a client can take to complete a TLS handshake, send a request's
     headers and body, and read a response.

     What about Rocket's own [connection timeouts]? Depending on the version
     of `hyper-util` in use, the HTTP/1 header timeout may only take effect
     once Rocket has determined which version of HTTP the client is using.
     An HTTP/2 client, in turn, can respond to every keep-alive ping without
     ever completing a file upload! Ensure that the proxy terminating HTTP/2
     also times out individual streams.

     If your application makes use of WebSockets, you'll want to configure
     both `max_frame_size` and `max_message_size` via [`WebSocket::config()`].
     A single message can span any number of frames. Thus, even if we limit
     the size of each frame to 1KiB, Rocket can still buffer an entire 64MiB
     message per connection by default. A proxy that simply tunnels the
     connection cannot enforce either limit.

     Keep in mind that passing `rocket_ws::Config::default()` to `config()`
     increases the size of each connection's read buffer from 8KiB to 128KiB.
     To retain the default of 8KiB, call `.read_buffer_size(8 * 1024)` on the
     configuration as well.

  4. **Service Management**

     As your application matures, you'll need to deploy updated versions to your
     production environment, stopping the existing application and starting the
     new one in its place. In a managed environment, you can likely rely on the
     environment to provide these mechanisms. In a self-managed environment,
     using a service manager like `systemd`, _in addition_ to a reverse proxy,
     is recommended.

     In either case, it's important to know that once a Rocket application has
     started, it will run until [graceful shutdown] is initiated. Your
     application should leverage Rocket's graceful shutdown mechanisms such as
     the [`Shutdown`] future and [shutdown fairings] to clean-up resources
     before terminating. You should also ensure that the graceful shutdown
     configuration is aligned with your environment. For example, Kubernetes
     issues a `SIGTERM` signal to initiate termination which Rocket listens for
     by default, but other environments may send other signals which you might
     need to enable as [triggers].

     Note that a request handler and its response fairings can continue to
     run even after the client has disconnected. For instance, a handler
     awaiting the result of a database query can continue to do so
     indefinitely. If you'd like to limit how long a query can run or how
     many can run concurrently, do so in your application or at the database.
     To be notified when Rocket is shutting down, a long-running handler can
     await [`Shutdown`].

The following section addresses these concerns and more for common deployment
scenarios.

[`WebSocket::config()`]: @api/v0.5/rocket_ws/struct.WebSocket.html#method.config
[connection timeouts]: ../configuration/#connection-timeouts
[DDoS mitigation]: @github/issues/1405
[graceful shutdown]: @api/v0.5/rocket/config/struct.Shutdown.html
[`Shutdown`]: @api/v0.5/rocket/struct.Shutdown.html
[shutdown fairings]: @api/v0.5/rocket/fairing/trait.Fairing.html#method.on_shutdown
[triggers]: @api/v0.5/rocket/config/struct.Shutdown.html#triggers

## Common Scenarios

### Self-Managed

In a _self-managed_ environment, you are typically responsible for all facets of
deployment and service management. In exchange, a self-managed environment
typically incurs the lowest financial cost.

You must decide whether you manage your Rocket application _directly_, by
installing, configuring, and running a service manager, load balancer, and
Rocket application, or _indirectly_ by installing and configuring an application
management service like [kubernetes], [k3s], or [dokku]. Because indirect
self-management typically revolves around [containerization], covered in the
next section, we focus on _direct_ self-management here.

[kubernetes]: https://kubernetes.io/
[k3s]: https://k3s.io/
[dokku]: https://dokku.com/

Our recommendation for a direct self-managed deployment is to:

  - **Compile for the remote target (i.e, the VPS), bundle, and copy.**

    Compile your application for the remote target and bundle the binary with
    its assets. You may need to cross-compile for the remote target: we
    recommend using [`cargo-zigbuild`]. Before cross-compiling, you'll also need
    to install the Rust toolchain for the target.

    The script below performs these steps, producing a gzipped archive ready to
    be copied to a remote server.

    ```sh
    ## configure these for your environment
    PKG="app"                                    # cargo package name
    TARGET="x86_64-unknown-linux-gnu"            # remote target
    ASSETS=("Rocket.toml" "static" "templates")  # list of assets to bundle
    BUILD_DIR="target/${TARGET}/release"         # cargo build directory

    ## ensure target toolchain is present
    rustup target add $TARGET

    ## cross-compile
    cargo zigbuild --target $TARGET --release

    ## bundle
    tar -cvzf "${PKG}.tar.gz" "${ASSETS[@]}" -C "${BUILD_DIR}" "${PKG}"
    ```

  - **Run the application as a managed service.**

    Once the bundle is at the remote server, use a service manager to start,
    monitor, and stop the application. As an example, assuming the bundle
    produced by the script above was extracted to `/www/pkg`, the following
    `systemd` service file defines a service for the application:

    ```ini
    [Unit]
    Description=Rocket Application
    After=network.target

    [Service]
    Type=simple
    WorkingDirectory=/www/pkg
    ExecStart=/www/pkg/pkg
    User=pkg
    Group=pkg
    Restart=always

    [Install]
    WantedBy=multi-user.target
    ```

    You'll want to modify the service file as needed. Consider particularly the
    `User` and `Group`: that user/group will need to be authorized to access the
    `WorkingDirectory`.

    Write the service file to the `systemd` services directory (for example,
    `/etc/systemd/system/pkg.service`). You can now interact with the service as
    usual:

    ```sh
    systemctl [status,enable,start,stop,restart,disable] pkg
    ```

    If the service is running but the server doesn't appear to be responding,
    ensure that you've set the address and port you expect in the `[default]`,
    `[global]`, and/or `[production]` sections of `Rocket.toml` or via another
    configuration source. For example, you may wish to set systemd `Service`
    environment variables:

    ```diff
    [Service]
    + Environment=ROCKET_ADDRESS=127.0.0.1
    + Environment=ROCKET_PORT=8000
    ```

  - **Configure a reverse proxy for the application.**

    Finally, configure a reverse proxy to serve requests to the running
    application server. As an example, a simple NGINX reverse proxy
    configuration file for the application above might look like:

    ```conf
    server {
        listen 80;

        location / {
            proxy_pass http://127.0.0.1:8000;
            proxy_set_header X-Real-IP $remote_addr;
            proxy_set_header X-Forwarded-Proto $scheme;
        }
    }
    ```

    Note that we configure NGINX to forward the actual remote IP via the
    `X-Real-IP` header, which Rocket uses by default via [`ip_header`].

    NGINX overwrites any `X-Real-IP` header sent by the client, so the value
    can be trusted as long as the application is only reachable via NGINX.
    Otherwise, clients can send the header themselves to spoof their IP; set
    `ip_header = false` if the application isn't behind such a proxy. This
    applies whenever the address is used for access control, rate limiting,
    or audit attribution.

[`cargo-zigbuild`]: https://github.com/rust-cross/cargo-zigbuild
[`ip_header`]: @api/v0.5/rocket/config/struct.Config.html#structfield.ip_header

### Containerization

In a _containerization_ environment, you are responsible for writing a
`Dockerfile` or `Containerfile` which you provide to an application platform.
The platform may be self-managed, as with [k3s] or [dokku], or fully-managed, as
with Google Cloud Run or Heroku.

Below you'll find an example of a `Dockerfile` that:

  - Builds the application with the latest stable Rust compiler.
  - Uses `--mount=type=cache` to avoid recompiling dependencies.
  - Uses a second stage to create a slim (~100MiB), ready-to-deploy image with
    only what's needed.
  - Bundles all of an application's assets in the container.

```dockerfile
FROM docker.io/rust:1-slim-bookworm AS build

## cargo package name: customize here or provide via --build-arg
ARG pkg=rocket-app

WORKDIR /build

COPY . .

RUN --mount=type=cache,target=/build/target \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    set -eux; \
    cargo build --release; \
    objcopy --compress-debug-sections target/release/$pkg ./main

################################################################################

FROM docker.io/debian:bookworm-slim

WORKDIR /app

## copy the main binary
COPY --from=build /build/main ./

## copy runtime assets which may or may not exist
COPY --from=build /build/Rocket.tom[l] ./
COPY --from=build /build/stati[c] ./static/
COPY --from=build /build/template[s] ./templates/

## ensure the container listens globally on port 8080
ENV ROCKET_ADDRESS=0.0.0.0
ENV ROCKET_PORT=8080

CMD ./main
```

You will need to modify the `pkg` `ARG` or provide it via the command-line:

```sh
docker build --build-arg pkg=cargo_package_name -t app  .
```

You may also need to make the following changes:

  * Add/remove/modify `ENV` variables as needed.
  * Modify the expected `target/release/$pkg` directory.
  * Add more assets to `COPY` to the final image.

Finally, we recommend the following `.dockerignore` file to avoid copying
unnecessary artifacts:

```gitignore
target
.cargo
**/*.sh
**/*.tar.gz
```

### Fully-Managed

In a _fully-managed_ environment, you provide a service with your source code
and instructions on how to build and run your application. The `Dockerfile` in
the [containerization] section, coupled with a configuration file that instructs
the service to build it, may be one such example.

Because the specifics on deploying to a fully-managed environment depend on the
environment, we provide only the following general guidelines:

  * **Ensure the address and port are set as required.**

    Most environments require your application to listen on `0.0.0.0`. Ensure
    `ROCKET_ADDRESS=0.0.0.0`.

    Some environments require your application to listen on specific ports.
    Remember to set the port as required. For example, if the service requires
    your application to listen on a port provided by a `$PORT` environment
    variable, set `ROCKET_PORT=$PORT` before starting your application.

  * **Compile or run with `--release`.**

    Ensure that you run `cargo` commands with `--release`. Besides compiling
    with optimizations, compiling with `--release` sets the default
    [configuration profile] to `release`.

  * **Enable debug logging if the application misbehaves.**

    The default log level in `--release` (the release profile) is `critical`.
    This level may omit messages helpful in understanding application
    misbehavior. To reenable those messages, set `ROCKET_LOG_LEVEL=debug`.

[configuration profile]: ../configuration/#profiles
