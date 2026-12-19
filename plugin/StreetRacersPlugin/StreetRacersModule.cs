using AssettoServer.Server.Plugin;
using Autofac;

namespace StreetRacersPlugin;

public class StreetRacersModule : AssettoServerModule
{
    protected override void Load(ContainerBuilder builder)
    {
        builder.RegisterType<StreetRacersService>()
            .AsSelf()
            .As<IAssettoServerAutostart>()
            .SingleInstance();
    }
}
